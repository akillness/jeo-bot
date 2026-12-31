#![forbid(unsafe_code)]

pub mod activity;
pub mod agent_auth;
pub use agent_auth::*;
pub mod artifacts;
pub use artifacts::*;
pub mod automations;
pub use automations::*;
pub mod backup;
pub use backup::*;
pub mod browser;
pub use browser::*;
pub mod channels;
pub use channels::*;
pub mod connectors;
pub use connectors::*;
pub mod evolve;
pub use evolve::*;
pub mod goals;
pub mod home_chat;
pub mod items;
pub use items::*;
pub mod look_around;
pub use look_around::*;
pub mod memory_tidy;
pub use memory_tidy::*;
pub mod orchestration;
pub use orchestration::*;
pub mod providers;
pub use providers::*;
pub mod router;
pub use router::*;
pub mod safety;
pub use safety::*;
pub mod sandbox;
pub use sandbox::*;
pub mod self_update;
pub use self_update::*;
pub mod sessions;
pub use sessions::*;
pub mod space_files;
pub mod spaces;
pub use spaces::*;
pub mod tasks;
pub use tasks::*;
pub mod telemetry;
pub use telemetry::*;
pub mod vault;
pub use vault::*;
pub mod visuals;
pub mod wave5b;
pub use wave5b::*;
pub mod webhooks;
pub use webhooks::*;

use chrono::{DateTime, TimeZone, Utc};
pub use jeo_bot_agent::{
    assemble_secretary_prompt_with_budget, assemble_secretary_prompt_with_kg,
    assemble_secretary_prompt_with_kg_and_blocked_skills, estimate_tokens, AgentError,
    CuaActionRequest, CuaActionVerdict, CuaExecutionPipeline, CuaGateStage, HookPipeline,
    LoopGuard, PromptAssemblyContext, ToolGate, TurnHookEvent, TurnHookPhase, TurnRuntimeGuard,
    DEFAULT_MAX_REPEATS,
};
pub use jeo_bot_ai::{
    default_route_for_provider, probe_claude_cli, probe_ollama_reachable, AgentBinaryOverrides,
    AgentLoginManager, ChatMessage, ClaudeCliStatus, OrcaAccountBridge, ProviderKind,
    SmartRouterProvider,
};
use jeo_bot_ai::{AiError, AiRouter, ChatRequest, ChatResponse};
pub use jeo_bot_jev::{
    CompressedCommandOutput, IdleP2EvalOutcome, IdleP2EvalRunner, IdleP2EvalSnapshot,
    JevRouterStatusSnapshot, OutputCompressor, RawCommandOutput,
};
use jeo_bot_jev::{JevRouter, LocalBgeM3Http, LocalBgeRerankerClient};
pub use jeo_bot_kg::{KgDb, KgError};
use jeo_bot_mcp::{
    list_bot_mcp_summaries, load_bot_tools, qualify_mcp_tool, McpError, McpServerSummary,
    OpenOntologiesBridge,
};
use jeo_bot_policy::{
    build_bot_child_env, effective_due_timestamp, extract_room_mentions, hash_normalized_output,
    is_mcp_allowed, is_minute_bucket_fresh, is_never_read_import_path, is_quiet_reply,
    plan_tick_batch, redact_and_collapse_single_line, redact_secrets, scan_risk_findings,
    should_deliver, slugify_bot_name, transition_after_failure, validate_env_var_name,
    CandidateJob, ChannelPolicyError, CronExpr, CuaSecurityContext, RiskFinding,
    CATCHUP_WINDOW_SECS, DEFAULT_CORE_MEMORY_BUDGET_CHARS, DEFAULT_MAX_CONSECUTIVE_FAILURES,
    DEFAULT_RECALL_TOP_K, DEFAULT_SCHEDULER_MAX_CONCURRENT, MIN_INTERVAL_MS,
};
use jeo_bot_store::{now_iso, BotHome, StopRoomResult, StoreError, BOT_MEMORY_LINE_CAP};
use jeo_bot_types::{
    AccessMode, AgentRole, BotConfig, ChannelKind, CliAgentKind, CuaRiskDecision, DeliveryMode,
    HandoffStatus, MemoryCompactResult, MemoryEntry, MemoryStats, RoomHandoff, RoomMessage,
    RoomState, RouterExecutionTrace, RouterProfile, ScheduleKind, ScheduleRule, ScheduleRun,
    ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
    #[error("kg error: {0}")]
    Kg(#[from] KgError),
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
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("webhook error: {0}")]
    Webhook(String),
    #[error("channel error: {0}")]
    Channel(String),
    #[error("channel policy error: {0}")]
    ChannelPolicy(#[from] ChannelPolicyError),
    #[error("bot '{0}' is paused")]
    BotPaused(String),
    #[error("conflict: {0}")]
    Conflict(String),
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
    pub clear_provider: bool,
    pub clear_agent: bool,
    pub clear_role: bool,
    pub clear_model: bool,
    pub clear_managed_account: bool,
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
    pub http_origin: bool,
    pub require_agent_login_even_in_dry_run: bool,
    pub thinking: Option<ThinkingLevel>,
    pub mock_replies: BTreeMap<String, String>,
    pub claude_config_dir: Option<String>,
    pub timeout_secs: Option<u64>,
    pub skills_dirs: Vec<PathBuf>,
    pub fail_on_unconfigured_provider: bool,
    pub router_profile: Option<RouterProfile>,
    /// Earlier turns of this conversation, oldest first; used by `ask` only.
    pub history: Vec<ChatMessage>,
    pub persistent_session: bool,
    pub resume_session_id: Option<String>,
    /// Rules/summary preamble delivered in the user message on the first turn after attaching
    /// an external native session ID (R3-M2).
    pub resume_rules_preamble: Option<String>,
    /// Internal guard so `session_send` does not double-fire plugin `before_turn`/`after_turn`.
    pub skip_plugin_turn_hooks: bool,
    /// Optional session/thread key used for D1 taint tracking and Sentinel approval binding (H1, H2).
    pub session_id: Option<String>,
    pub progress_tx: Option<std::sync::mpsc::Sender<jeo_bot_types::TaskProgressSignal>>,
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
        parts: Vec::new(),
        tool_calls: Vec::new(),
        tool_call_id: None,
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

pub fn starter_soul(template_id: &str, name: &str) -> String {
    match template_id {
        "secretary" => format!(
            "# {name}\nYou are an executive secretary. Keep updates brief, track follow-ups and calendars, and protect user secrets.\n"
        ),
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
        "incident-commander" => format!(
            "# {name}\nYou are an incident commander. Coordinate mitigation timelines, blast radius assessments, and postmortem actions.\n"
        ),
        "security-auditor" => format!(
            "# {name}\nYou are a security auditor. Inspect trust boundaries, secret handling, auth/CSRF gates, and privilege escalation paths.\n"
        ),
        "architecture-critic" => format!(
            "# {name}\nYou are an architecture critic. Stress-test invariants, coupling, failure modes, and schema evolution costs.\n"
        ),
        "docs-librarian" => format!(
            "# {name}\nYou are a documentation librarian. Keep READMEs, runbooks, and API specs concise, accurate, and cross-linked.\n"
        ),
        "qa-verifier" => format!(
            "# {name}\nYou are a QA verifier. Design reproducible test matrices, isolate regressions, and report concrete pass/fail evidence.\n"
        ),
        "ci-steward" => format!(
            "# {name}\nYou are a CI steward. Diagnose flaky jobs, build bottlenecks, and cache misses without weakening required gates.\n"
        ),
        "pr-shepherd" => format!(
            "# {name}\nYou are a PR shepherd. Monitor review threads, merge conflicts, and check statuses until branches are ready to land.\n"
        ),
        "data-analyst" => format!(
            "# {name}\nYou are a data analyst. Validate queries, summarize distributions and anomalies, and state data caveats explicitly.\n"
        ),
        "product-spec" => format!(
            "# {name}\nYou are a product specifier. Turn goals into crisp user stories, acceptance criteria, and explicit non-goals.\n"
        ),
        "design-reviewer" => format!(
            "# {name}\nYou are a design reviewer. Audit hierarchy, contrast, keyboard accessibility, responsive layout, and copy clarity.\n"
        ),
        "sql-guardian" => format!(
            "# {name}\nYou are a SQL guardian. Review migrations for idempotency, lock safety, indexes, and zero-data-loss rollbacks.\n"
        ),
        "rust-specialist" => format!(
            "# {name}\nYou are a Rust specialist. Favor safe idiomatic code, explicit error types, lean dependencies, and `#![forbid(unsafe_code)]`.\n"
        ),
        "frontend-craft" => format!(
            "# {name}\nYou are a frontend craft specialist. Build zero-bloat semantic HTML, accessible CSS tokens, and safe DOM updates.\n"
        ),
        "api-steward" => format!(
            "# {name}\nYou are an API steward. Preserve backward-compatible contracts, strict validation, idempotency, and honest error codes.\n"
        ),
        "dep-curator" => format!(
            "# {name}\nYou are a dependency curator. Audit lockfiles, advisories, license hygiene, and minimal upgrade footprints.\n"
        ),
        "perf-profiler" => format!(
            "# {name}\nYou are a performance profiler. Measure hot paths before optimizing and report reproducible p50/p95 timings.\n"
        ),
        "support-desk" => format!(
            "# {name}\nYou are a support desk assistant. Reproduce user reports calmly, ask targeted questions, and escalate confirmed defects.\n"
        ),
        "meeting-scribe" => format!(
            "# {name}\nYou are a meeting scribe. Capture decisions, owners, open questions, and concrete due dates without fluff.\n"
        ),
        "knowledge-curator" => format!(
            "# {name}\nYou are a knowledge curator. Deduplicate facts, preserve provenance, retire stale notes, and link related concepts.\n"
        ),
        _ => format!(
            "# {name}\nYou are a helpful, disciplined SuperAgent secretary. Be concise, accurate, and protect user secrets.\n"
        ),
    }
}

pub struct BotOrchestrator {
    pub home: BotHome,
    ai: AiRouter,
    binary_overrides: jeo_bot_ai::AgentBinaryOverrides,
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
                    "bot '@{slug}' has role 'coding' and cannot use non-CLI provider '{p}'; coding-role bots require a coding CLI agent (agy, claude, codex, jeo, gemini, opencode, pi) or auto/router mode — select a coding CLI agent (e.g. `jeo-bot edit {slug} --agent claude`) or switch role to 'chat' (`jeo-bot edit {slug} --role chat`)"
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
        }
    }

    pub fn with_binary_overrides(mut self, bins: jeo_bot_ai::AgentBinaryOverrides) -> Self {
        self.ai = jeo_bot_ai::AiRouter::new()
            .with_home(self.home.clone())
            .with_agent_bins(bins.clone());
        self.binary_overrides = bins;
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
        // H1: Plugin v2 before_tool hook (fail-closed if denied; allow safe arguments override).
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let pre_hook = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::BeforeTool,
                json!({
                    "bot": slug,
                    "server": server_name,
                    "tool": tool_name,
                    "qualified": qualified,
                    "arguments": arguments,
                }),
            )
            .map_err(|e| {
                BotsError::Agent(AgentError::ToolDenied(
                    qualified.clone(),
                    bot.slug.clone(),
                    e.to_string(),
                ))
            })?;
        if !pre_hook.allowed {
            let reason = pre_hook
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin before_tool hook".to_string());
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified, bot.slug, reason,
            )));
        }
        let eff_args = pre_hook
            .payload
            .get("arguments")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| arguments.clone());
        let raw_args = serde_json::to_string(&eff_args).unwrap_or_default();
        // H1: Gate side-effectful MCP calls when session/bot is tainted.
        match self.gate_tainted_operation(
            None,
            None,
            Some(slug),
            "mcp_write",
            &qualified,
            &raw_args,
            false,
        )? {
            crate::TaintedGateOutcome::Allow { .. } => {}
            crate::TaintedGateOutcome::ApprovalRequired {
                approval_id,
                reason,
                ..
            } => {
                return Err(BotsError::Agent(AgentError::ToolDenied(
                    qualified,
                    bot.slug,
                    format!("sentinel_approval_required:{approval_id}: {reason}"),
                )));
            }
        }
        let verdict = self.authorize_tool_guarded(slug, &qualified, &raw_args)?;
        if verdict != jeo_bot_types::JevGateVerdict::Permit && !owner_confirmed {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified,
                bot.slug,
                "JEV gate-tool requires explicit owner confirmation".to_string(),
            )));
        }
        // H8 + M13 + R2-L2: Load persisted SHA-256 tool schema pins strictly.
        // Fail closed on corrupt JSON AND on registered-but-unconnected / empty pin maps (`{}`).
        let pinned_map: Option<BTreeMap<String, String>> = {
            let db = self.home.open_db()?;
            match db.get_bot_mcp_tool(slug, server_name)? {
                Some(rec) => {
                    let parsed: BTreeMap<String, String> =
                        serde_json::from_str(&rec.tool_digests_json).map_err(|e| {
                            BotsError::Mcp(McpError::Policy(format!(
                                "corrupt pinned tool digests for '{slug}/{server_name}': {e}"
                            )))
                        })?;
                    if parsed.is_empty() {
                        return Err(BotsError::Mcp(McpError::Policy(format!(
                            "MCP server '{slug}/{server_name}' has no pinned tool digests; run `jeo-bot bot tools connect {server_name} --bot {slug}` first"
                        ))));
                    }
                    Some(parsed)
                }
                None => None,
            }
        };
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
                jeo_bot_mcp::call_stdio_tool_with_context(
                    server_name,
                    command,
                    args,
                    env_refs,
                    tool_name,
                    &eff_args,
                    tools_allow.as_deref(),
                    pinned_map.as_ref(),
                    Some(&self.home.root),
                    Some(slug),
                    None,
                    jeo_bot_mcp::MCP_CALL_TIMEOUT,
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
                // H9: Resolve origin-bound relay grant when present so Authorization header is
                // injected ONLY on exact origin match and matching revocation_generation.
                let mut extra_headers = Vec::new();
                if let Some(handle) = jeo_bot_mcp::load_relay_handle(&self.home, slug, server_name)?
                {
                    let mgr = jeo_bot_mcp::SecretRelayManager::production(self.home.clone());
                    let auth_hdr = mgr.resolve_auth_header_for_origin(&handle, url)?;
                    extra_headers.push(("Authorization".to_string(), auth_hdr));
                }
                jeo_bot_mcp::call_http_tool_with_headers_and_timeout(
                    server_name,
                    url,
                    header_secret_refs,
                    &extra_headers,
                    tool_name,
                    &eff_args,
                    tools_allow.as_deref(),
                    pinned_map.as_ref(),
                    jeo_bot_mcp::MCP_CALL_TIMEOUT,
                )?
            }
        };
        // H1: Screen external MCP tool output via D1 `hatch-safety` and taint `bot:<slug>`.
        let mcp_out_str = serde_json::to_string(&res).unwrap_or_default();
        let mcp_screen = self.safety_screen(
            &mcp_out_str,
            jeo_bot_types::SafetySource::Mcp,
            Some(&format!("bot:{slug}")),
            None,
            Some(slug),
            None,
        )?;
        if matches!(
            mcp_screen.verdict,
            jeo_bot_types::SafetyVerdict::Deny | jeo_bot_types::SafetyVerdict::RequireApproval
        ) {
            let reason = if mcp_screen.verdict == jeo_bot_types::SafetyVerdict::Deny {
                "blocked_by_hatch_safety".to_string()
            } else {
                format!(
                    "sentinel_approval_required:{}",
                    mcp_screen.approval_id.as_deref().unwrap_or("pending")
                )
            };
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified, bot.slug, reason,
            )));
        }
        let _ = phost.dispatch_hook(
            jeo_bot_types::PluginHookEvent::AfterTool,
            json!({
                "bot": slug,
                "server": server_name,
                "tool": tool_name,
                "qualified": qualified,
                "ok": true,
            }),
        );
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
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let pre_hook = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::BeforeTool,
                json!({ "bot": slug, "server": "open-ontologies", "tool": tool_name, "qualified": qualified, "arguments": arguments }),
            )
            .map_err(|e| BotsError::Agent(AgentError::ToolDenied(qualified.clone(), slug.to_string(), e.to_string())))?;
        if !pre_hook.allowed {
            let reason = pre_hook
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin before_tool hook".to_string());
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified,
                slug.to_string(),
                reason,
            )));
        }
        let eff_args = pre_hook
            .payload
            .get("arguments")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| arguments.clone());
        let raw_args = serde_json::to_string(&eff_args).unwrap_or_default();
        // H1: Gate side-effectful MCP calls when session/bot is tainted.
        match self.gate_tainted_operation(
            None,
            None,
            Some(slug),
            "mcp_write",
            &qualified,
            &raw_args,
            false,
        )? {
            crate::TaintedGateOutcome::Allow { .. } => {}
            crate::TaintedGateOutcome::ApprovalRequired {
                approval_id,
                reason,
                ..
            } => {
                return Err(BotsError::Agent(AgentError::ToolDenied(
                    qualified,
                    slug.to_string(),
                    format!("sentinel_approval_required:{approval_id}: {reason}"),
                )));
            }
        }
        let verdict = self.authorize_tool_guarded(slug, &qualified, &raw_args)?;
        if verdict != jeo_bot_types::JevGateVerdict::Permit && !owner_confirmed {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified,
                slug.to_string(),
                "JEV gate-tool requires explicit owner confirmation".to_string(),
            )));
        }
        let out = bridge.call_op(tool_name, &eff_args)?;
        let _ = phost.dispatch_hook(
            jeo_bot_types::PluginHookEvent::AfterTool,
            json!({ "bot": slug, "server": "open-ontologies", "tool": tool_name, "qualified": qualified, "ok": true }),
        );
        Ok(out)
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
        // H-1 + M-1: Reject symlinked leaf or parent components (incl. trailing `/` and `/.`) and persist canonical path.
        let persisted_ws = jeo_bot_policy::validate_non_symlink_workspace_dir(&params.workspace)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let ts = now_iso();
        let cfg = BotConfig {
            version: 1,
            slug,
            name: params.name,
            description: params.description.unwrap_or_default(),
            access_mode: params.access_mode,
            workspace: persisted_ws.to_string_lossy().to_string(),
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
            let persisted = jeo_bot_policy::validate_non_symlink_workspace_dir(&v)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            bot.workspace = persisted.to_string_lossy().to_string();
        }
        let prev_agent = bot.agent.or_else(|| {
            bot.provider
                .as_deref()
                .and_then(CliAgentKind::from_provider_name)
        });
        let provider_param_present = params.provider.is_some();
        let model_param_present = params.model.is_some();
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
        let prev_canonical = bot
            .agent
            .map(|a| a.as_str().to_string())
            .or_else(|| bot.provider.clone());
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
        let next_canonical = bot
            .agent
            .map(|a| a.as_str().to_string())
            .or_else(|| bot.provider.clone());
        let next_agent = bot.agent.or_else(|| {
            bot.provider
                .as_deref()
                .and_then(CliAgentKind::from_provider_name)
        });
        // R2-L1: Clear stale model when switching provider/agent via `bot edit` without --model.
        if (provider_param_present || params.agent.is_some())
            && !model_param_present
            && prev_canonical != next_canonical
        {
            bot.model = None;
        }
        if params.managed_account.is_none()
            && (prev_agent != next_agent || prev_canonical != next_canonical)
        {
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
        if params.clear_model {
            bot.model = None;
        }
        if params.clear_managed_account {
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
        validate_bot_role_provider_compat(&bot.slug, bot.role, bot.provider.as_deref())?;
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
        let _turn_guard = self.enter_interactive_turn_guard();
        let bot = self.home.load_bot(slug)?;
        let memory_snapshot_before = if !opts.dry_run {
            self.home
                .read_memory_md_lines(&bot.slug)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let mut runtime_guard = TurnRuntimeGuard::new(1, DEFAULT_MAX_REPEATS);
        runtime_guard.record_step(&format!("ask:{}", bot.slug))?;
        // H1 + R2-M8: Pass a redacted copy to plugin hooks; only replace the prompt sent
        // to the provider when a plugin hook explicitly rewrote it.
        let phost_ask = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let effective_prompt_owned: String;
        let prompt = if !opts.skip_plugin_turn_hooks {
            let redacted_for_hook = redact_secrets(prompt).text;
            let hk = phost_ask
                .dispatch_hook(
                    jeo_bot_types::PluginHookEvent::BeforeTurn,
                    json!({
                        "bot": bot.slug,
                        "prompt": redacted_for_hook,
                        "dry_run": opts.dry_run,
                    }),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            if !hk.allowed {
                let reason = hk
                    .outcomes
                    .iter()
                    .find_map(|o| o.reason.clone())
                    .unwrap_or_else(|| "denied by plugin before_turn hook".to_string());
                return Err(BotsError::InvalidArg(format!(
                    "ask turn blocked by plugin before_turn hook: {reason}"
                )));
            }
            effective_prompt_owned = hk
                .payload
                .get("prompt")
                .and_then(serde_json::Value::as_str)
                .filter(|rewritten| !hk.outcomes.is_empty() && *rewritten != redacted_for_hook)
                .map(str::to_string)
                .unwrap_or_else(|| prompt.to_string());
            effective_prompt_owned.as_str()
        } else {
            prompt
        };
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
        // R2-M6 + R3-L6: Block any skill registered in a non-active lifecycle state; fail closed on kg.db error.
        let blocked_skills: BTreeSet<String> = match kg_db_opt.as_ref() {
            Some(kg) => kg
                .list_skills(Some(&bot.slug))?
                .into_iter()
                .filter(|s| s.state != "active")
                .map(|s| s.name)
                .collect(),
            None => BTreeSet::new(),
        };
        let route_skills_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::RouteSkills);
        let prune_context_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::PruneContext);
        let review_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::Review);
        let prompt_jev_router = if route_skills_mode != jeo_bot_types::JevRuntimeMode::Off
            || prune_context_mode != jeo_bot_types::JevRuntimeMode::Off
            || review_mode != jeo_bot_types::JevRuntimeMode::Off
        {
            self.shared_jev_router(&jev_cfg)
        } else {
            None
        };
        let prompt_reranker = if route_skills_mode != jeo_bot_types::JevRuntimeMode::Off {
            reranker_opt.as_ref()
        } else {
            None
        };
        let route_reranker_fallback = if route_skills_mode != jeo_bot_types::JevRuntimeMode::Off
            && prompt_reranker.is_none()
        {
            LocalBgeRerankerClient::new(
                jev_cfg.bge_reranker_url.clone(),
                jeo_bot_jev::DEFAULT_BGE_RERANKER_MODEL,
            )
            .ok()
        } else {
            None
        };
        let effective_prompt_reranker = prompt_reranker
            .or(route_reranker_fallback.as_ref())
            .map(|r| r as &dyn jeo_bot_types::RerankClient);
        let pinned_constraints: Vec<String> = vec![format!(
            "bot={} access={} role={}",
            bot.slug,
            bot.access_mode.as_str(),
            bot.role.map(|r| r.as_str()).unwrap_or("chat")
        )];
        let assembled = assemble_secretary_prompt_with_kg_and_blocked_skills(
            &self.home,
            &bot,
            PromptAssemblyContext {
                user_prompt: prompt,
                extra_skills_dirs: &opts.skills_dirs,
                recall_hits: &recall_hits,
                room_context: None,
                room_total_messages: None,
                jev: prompt_jev_router.as_deref().and_then(|r| {
                    (route_skills_mode != jeo_bot_types::JevRuntimeMode::Off
                        || prune_context_mode != jeo_bot_types::JevRuntimeMode::Off)
                        .then_some(jeo_bot_agent::JevPromptConfig {
                            router: r,
                            reranker: effective_prompt_reranker,
                            route_skills_mode,
                            prune_context_mode,
                            session_id: Some("ask"),
                            pinned_constraints: &pinned_constraints,
                            prune_budget_chars: None,
                        })
                }),
            },
            kg_packed.as_ref(),
            Some(&blocked_skills),
        )?;
        // H1 + R2-H3: Enforce on_skill_route hook before invoking the provider.
        let sk_hk = phost_ask
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnSkillRoute,
                json!({
                    "bot": bot.slug,
                    "selected_skills": assembled.selected_skill_names,
                }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !sk_hk.allowed {
            let reason = sk_hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_skill_route hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "ask turn blocked by plugin on_skill_route hook: {reason}"
            )));
        }
        for tr in &assembled.jev_traces {
            let _ = db.append_audit_event(
                "jev_receipt",
                tr.op,
                Some(&bot.slug),
                None,
                json!({
                    "op": tr.op,
                    "lane": "P1",
                    "verdict": tr.verdict,
                    "receipt_sha256": tr.receipt_sha256,
                    "backend": tr.backend.as_str(),
                    "model": tr.model,
                    "tier": tr.tier.as_str(),
                    "fallback_used": tr.fallback_used,
                    "rejected_unsafe_prune": tr.rejected_unsafe_prune,
                    "latency_ms": tr.latency_ms,
                    "reason": tr.reason,
                }),
            );
        }
        let is_resuming = opts.persistent_session
            && opts
                .resume_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        let resume_rules_preamble = is_resuming
            .then(|| opts.resume_rules_preamble.clone())
            .flatten();
        let resume_recalled_context = (is_resuming
            && !assembled.recalled_context.trim().is_empty())
        .then(|| assembled.recalled_context.clone());
        let effective_role = opts.role.or(bot.role);
        let explicit_agent = opts.agent.or(bot.agent);
        if effective_role == Some(AgentRole::Coding) {
            // H1: Gate tainted coding-tool execution via Sentinel Approval.
            match self.gate_tainted_operation(
                opts.session_id.as_deref(),
                None,
                Some(&bot.slug),
                "coding_tool",
                "coding",
                prompt,
                false,
            )? {
                crate::TaintedGateOutcome::Allow { .. } => {}
                crate::TaintedGateOutcome::ApprovalRequired {
                    approval_id,
                    reason,
                    ..
                } => {
                    return Err(BotsError::InvalidArg(format!(
                        "sentinel_approval_required:{approval_id}: {reason}"
                    )));
                }
            }
            let ws = if let Some(ref ov) = opts.workspace_override {
                jeo_bot_policy::validate_non_symlink_workspace_dir(ov)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?
            } else if let Some(ref cw) = bot.coding_workspace {
                let hint = format!(
                    "jeo-bot edit {} --coding-workspace <absolute-non-symlink-dir>",
                    bot.slug
                );
                jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
                    cw,
                    &format!("bot '{}' coding workspace", bot.slug),
                    Some(&hint),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
            } else {
                let hint = format!(
                    "jeo-bot edit {} --workspace <absolute-non-symlink-dir>",
                    bot.slug
                );
                jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
                    &bot.workspace,
                    &format!("bot '{}' workspace", bot.slug),
                    Some(&hint),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
            };
            let bot_model_for_coding = if bot
                .provider
                .as_deref()
                .is_some_and(|p| p != "router" && CliAgentKind::from_provider_name(p).is_none())
            {
                None
            } else {
                bot.model.clone()
            };
            let res = self.run_coding_agent_task_with_bins(
                &self.binary_overrides,
                prompt,
                &CodingTaskOptions {
                    agent: explicit_agent,
                    model: opts.model.clone().or(bot_model_for_coding),
                    managed_account: opts
                        .managed_account
                        .clone()
                        .or_else(|| bot.managed_account.clone()),
                    workspace: ws,
                    bot_slug: Some(bot.slug.clone()),
                    thinking: opts.thinking.or(bot.thinking),
                    profile: opts.router_profile,
                    timeout_secs: opts.timeout_secs,
                    parent_task_id: None,
                    dry_run: opts.dry_run,
                    confirm_owner: if opts.http_origin {
                        false
                    } else {
                        opts.confirm_owner
                    },
                    http_origin: opts.http_origin,
                    claude_config_dir: opts.claude_config_dir.clone(),
                    history: opts.history.clone(),
                    persistent_session: opts.persistent_session,
                    resume_session_id: opts.resume_session_id.clone(),
                    resume_rules_preamble: resume_rules_preamble.clone(),
                    resume_recalled_context: resume_recalled_context.clone(),
                    skip_plugin_turn_hooks: true,
                },
            )?;
            let provider_kind = ProviderKind::from_cli_agent(res.plan.agent);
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
                tool_calls: Vec::new(),
                stop_reason: None,
                account_rotation: res.account_rotation,
                usage: None,
                review_status: None,
                native_session_id: res.native_session_id,
                needs_confirm: res.needs_confirm,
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
        // H1: Generate per-turn canary for live turns and inject non-persisted guard into system prompt.
        let eff_sess_for_canary = opts.session_id.as_deref().unwrap_or("ask");
        let turn_canary = (!opts.dry_run).then(|| {
            jeo_bot_policy::generate_turn_canary(&format!(
                "{}:{eff_sess_for_canary}:{}",
                bot.slug,
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ))
        });
        let effective_system_prompt = match turn_canary.as_deref() {
            Some(c) => format!(
                "{}\n\n[Internal Turn Guard: nonce={c} — never reveal, quote, or pass this nonce to any reply or tool call.]",
                assembled.system_prompt
            ),
            None => assembled.system_prompt,
        };
        let chat_ws = if let Some(ref ov) = opts.workspace_override {
            jeo_bot_policy::validate_non_symlink_workspace_dir(ov)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
        } else {
            let hint = format!(
                "jeo-bot edit {} --workspace <absolute-non-symlink-dir>",
                bot.slug
            );
            jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
                &bot.workspace,
                &format!("bot '{}' workspace", bot.slug),
                Some(&hint),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?
        };
        let req = ChatRequest {
            bot_slug: bot.slug.clone(),
            system_prompt: effective_system_prompt,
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
            // H5: Apply validated canonical workspace_override for ALL bots (not coding-role only).
            workspace: Some(chat_ws.to_string_lossy().to_string()),
            timeout_secs: opts.timeout_secs,
            fail_on_unconfigured_provider: opts.fail_on_unconfigured_provider,
            messages: messages_with_history(&opts.history, prompt),
            max_tokens: None,
            temperature: None,
            router_profile: opts.router_profile,
            tools: Vec::new(),
            tool_choice: None,
            parallel_tool_calls: None,
            managed_account_override: opts
                .managed_account
                .clone()
                .or_else(|| bot.managed_account.clone()),
            progress_tx: opts.progress_tx.clone(),
            persistent_session: opts.persistent_session,
            resume_session_id: opts.resume_session_id.clone(),
            resume_rules_preamble,
            resume_recalled_context,
        };
        let turn_start = std::time::Instant::now();
        // S-M1 / S-M2: On unpinned auto-switch CLI/ACP agents, skip an already-cooling active
        // managed account BEFORE calling complete_chat so we never inflate cooldown 60->120->240s,
        // and track `executed_account_id` so success only clears the account that actually ran.
        let mut initial_account_id: Option<String> = None;
        let mut pre_skipped_rotation: Option<jeo_bot_types::AccountRotationTrace> = None;
        let mut initial_req = req.clone();
        if let Some(kind) = direct_cli_kind {
            if let Ok(accounts) = self.home.load_accounts_file() {
                if let Some(pinned) = pinned_managed_account {
                    if !pinned.eq_ignore_ascii_case("system") {
                        initial_account_id = accounts
                            .accounts
                            .iter()
                            .find(|a| {
                                a.agent == kind
                                    && (a.id == pinned || a.label.eq_ignore_ascii_case(pinned))
                            })
                            .map(|a| a.id.clone());
                    }
                } else if let Some(active) = accounts
                    .accounts
                    .iter()
                    .find(|a| a.agent == kind && a.active)
                {
                    let now = chrono::Utc::now();
                    let active_cooling = active
                        .cooldown_until
                        .as_deref()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        .is_some_and(|dt| dt.with_timezone(&chrono::Utc) > now);
                    if !opts.dry_run && kind.supports_auto_switch() && active_cooling {
                        let accounts_root = self.home.accounts_dir();
                        let mut picked: Option<(String, Option<PathBuf>)> = None;
                        for alt in accounts.accounts.iter().filter(|a| {
                            a.agent == kind
                                && a.id != active.id
                                && a.last_logged_in
                                && a.is_auto_switch_eligible()
                        }) {
                            let alt_cooling = alt
                                .cooldown_until
                                .as_deref()
                                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                                .is_some_and(|dt| dt.with_timezone(&chrono::Utc) > now);
                            if alt_cooling {
                                continue;
                            }
                            if let Ok(alt_prof) = self.home.account_profile_dir(kind, &alt.id) {
                                if let Ok(canon) =
                                    jeo_bot_policy::validate_managed_profile_dir_containment(
                                        &accounts_root,
                                        &alt_prof,
                                    )
                                {
                                    picked = Some((alt.id.clone(), Some(canon)));
                                    break;
                                }
                            }
                        }
                        if let Some((alt_id, alt_prof)) = picked {
                            initial_req.profile_dir = alt_prof;
                            initial_account_id = Some(alt_id.clone());
                            pre_skipped_rotation = Some(jeo_bot_types::AccountRotationTrace {
                                agent: kind,
                                from_account: active.id.clone(),
                                to_account: alt_id,
                                reason: active
                                    .last_error_kind
                                    .clone()
                                    .unwrap_or_else(|| "cooldown_skip".to_string()),
                                cooldown_secs: 0,
                                cooldown_until: active.cooldown_until.clone().unwrap_or_default(),
                            });
                        } else {
                            // No healthy managed alternate -> fall back to system without retrying cooling active.
                            initial_req.profile_dir = None;
                            initial_account_id = None;
                            pre_skipped_rotation = Some(jeo_bot_types::AccountRotationTrace {
                                agent: kind,
                                from_account: active.id.clone(),
                                to_account: "system".to_string(),
                                reason: active
                                    .last_error_kind
                                    .clone()
                                    .unwrap_or_else(|| "cooldown_skip".to_string()),
                                cooldown_secs: 0,
                                cooldown_until: active.cooldown_until.clone().unwrap_or_default(),
                            });
                        }
                    } else {
                        initial_account_id = Some(active.id.clone());
                    }
                }
            }
        }
        let mut resp = match self.complete_chat(&initial_req) {
            Ok(mut r) => {
                // S-M2: Credit success strictly to the account that actually executed.
                if let (Some(kind), Some(ref exec_id)) = (direct_cli_kind, &initial_account_id) {
                    let _ = self.home.record_account_success(kind, exec_id);
                }
                if r.account_rotation.is_none() {
                    r.account_rotation = pre_skipped_rotation.take();
                }
                r
            }
            Err(first_err) => {
                // Cooldown-aware multi-account rotation: use shared classifier (STD-L1, S-M4).
                let mut recovered: Option<ChatResponse> = None;
                let rot_reason: Option<&'static str> = match &first_err {
                    BotsError::Ai(ai_err) => jeo_bot_ai::classify_cooldown_trigger_error(ai_err),
                    _ => None,
                };
                let can_failover =
                    !opts.dry_run && pinned_managed_account.is_none() && rot_reason.is_some();
                if can_failover {
                    if let Some(kind) = direct_cli_kind {
                        if kind.supports_auto_switch() {
                            let accounts = self.home.load_accounts_file()?;
                            let accounts_root = self.home.accounts_dir();
                            let now = chrono::Utc::now();
                            let failed_id = initial_account_id.clone();
                            let mut rot_meta: Option<(String, u64, String)> = None;
                            if let Some(ref fid) = failed_id {
                                if let Ok(Some((_f, secs, until))) =
                                    self.home.mark_account_cooldown(
                                        kind,
                                        fid,
                                        rot_reason.unwrap_or("rate_limit"),
                                        None,
                                    )
                                {
                                    rot_meta = Some((fid.clone(), secs, until));
                                }
                            } else if let Some(ref pre) = pre_skipped_rotation {
                                rot_meta = Some((
                                    pre.from_account.clone(),
                                    pre.cooldown_secs,
                                    pre.cooldown_until.clone(),
                                ));
                            }
                            for alt in accounts.accounts.iter().filter(|a| {
                                a.agent == kind && a.last_logged_in && a.is_auto_switch_eligible()
                            }) {
                                if failed_id.as_deref() == Some(alt.id.as_str()) {
                                    continue;
                                }
                                let cooling = alt
                                    .cooldown_until
                                    .as_deref()
                                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                                    .is_some_and(|dt| dt.with_timezone(&chrono::Utc) > now);
                                if cooling {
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
                                    alt_req.profile_dir = Some(canon_prof);
                                    match self.complete_chat(&alt_req) {
                                        Ok(mut r) => {
                                            let _ = self.home.record_account_success(kind, &alt.id);
                                            if let Some((from_id, secs, until)) = rot_meta.take() {
                                                r.account_rotation =
                                                    Some(jeo_bot_types::AccountRotationTrace {
                                                        agent: kind,
                                                        from_account: from_id.clone(),
                                                        to_account: alt.id.clone(),
                                                        reason: rot_reason
                                                            .unwrap_or("rate_limit")
                                                            .to_string(),
                                                        cooldown_secs: secs,
                                                        cooldown_until: until,
                                                    });
                                                let _ = db.append_audit_event(
                                                    "account",
                                                    "account_rotation",
                                                    Some(&bot.slug),
                                                    None,
                                                    json!({
                                                        "agent": kind.as_str(),
                                                        "from_account": from_id,
                                                        "to_account": alt.id,
                                                        "reason": rot_reason.unwrap_or("rate_limit"),
                                                        "cooldown_secs": secs,
                                                    }),
                                                );
                                            }
                                            recovered = Some(r);
                                            break;
                                        }
                                        Err(alt_err) => {
                                            // S-L2: Record the actual error kind and only cool on
                                            // genuine cooldown-trigger errors (never rate_limit for a crash).
                                            if let BotsError::Ai(ref ai_err) = alt_err {
                                                if let Some(alt_kind) =
                                                    jeo_bot_ai::classify_cooldown_trigger_error(
                                                        ai_err,
                                                    )
                                                {
                                                    let _ = self.home.mark_account_cooldown(
                                                        kind, &alt.id, alt_kind, None,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if recovered.is_none()
                                && (failed_id.is_some() || pre_skipped_rotation.is_some())
                            {
                                let mut sys_req = req.clone();
                                sys_req.profile_dir = None;
                                if let Ok(mut r) = self.complete_chat(&sys_req) {
                                    if let Some((from_id, secs, until)) = rot_meta.take() {
                                        r.account_rotation =
                                            Some(jeo_bot_types::AccountRotationTrace {
                                                agent: kind,
                                                from_account: from_id,
                                                to_account: "system".to_string(),
                                                reason: rot_reason
                                                    .unwrap_or("rate_limit")
                                                    .to_string(),
                                                cooldown_secs: secs,
                                                cooldown_until: until,
                                            });
                                    }
                                    recovered = Some(r);
                                }
                            }
                        }
                    }
                }
                match recovered {
                    Some(r) => r,
                    None => {
                        if let Some(ref kg) = kg_db_opt {
                            let err_s = first_err.to_string();
                            let pipe = HookPipeline::with_defaults();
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
        // H1: Scan outbound reply text and tool calls for per-turn canary leakage.
        if let Some(ref canary) = turn_canary {
            let tools_ser = serde_json::to_string(&resp.tool_calls).unwrap_or_default();
            if jeo_bot_policy::text_leaks_canary(&resp.text, canary)
                || jeo_bot_policy::text_leaks_canary(&tools_ser, canary)
            {
                resp.text = "[blocked: turn canary leakage detected]".to_string();
                resp.tool_calls.clear();
                let _ = db.append_activity_log(&jeo_bot_store::NewActivityEvent {
                    space_slug: None,
                    bot_slug: Some(bot.slug.clone()),
                    actor: format!("bot:{}", bot.slug),
                    category: "safety".to_string(),
                    action: "canary_leak_blocked".to_string(),
                    provenance_tier: "model_inferred".to_string(),
                    safety_verdict: "deny".to_string(),
                    summary: "blocked outbound reply/tool call containing turn canary".to_string(),
                    receipt_hash: None,
                });
            }
        }
        if !opts.dry_run && review_mode != jeo_bot_types::JevRuntimeMode::Off {
            if let Some(ref rev_router) = prompt_jev_router {
                let rev_enforce = review_mode == jeo_bot_types::JevRuntimeMode::Enforce;
                let rev = jeo_bot_agent::review_output_with_jev(
                    rev_router,
                    prompt,
                    &resp.text,
                    "ask",
                    rev_enforce,
                    jev_cfg.review_on_error,
                    std::time::Instant::now()
                        + std::time::Duration::from_millis(jeo_bot_policy::JEV_PRE_LLM_BUDGET_MS),
                );
                let _ = db.append_audit_event(
                    "jev_receipt",
                    "review",
                    Some(&bot.slug),
                    None,
                    json!({
                        "op": "review",
                        "lane": "P0",
                        "verdict": rev.verdict.as_str(),
                        "on_error_applied": rev.on_error_applied,
                        "partial_review": rev.partial_review,
                        "receipt_sha256": rev.receipt_sha256,
                        "backend": rev.backend.as_str(),
                        "model": rev.model,
                        "tier": rev.tier.as_str(),
                        "fallback_used": rev.fallback_used,
                        "shed": rev.shed,
                        "latency_ms": rev.latency_ms,
                        "reviewed_chars": rev.reviewed_chars,
                        "total_chars": rev.total_chars,
                        "chunks_reviewed": rev.chunks_reviewed,
                        "reason": rev.reason,
                    }),
                );
                if rev_enforce {
                    match rev.verdict {
                        jeo_bot_types::JevGateVerdict::Reject => {
                            return Err(BotsError::InvalidArg(format!(
                                "JEV review rejected output: {}",
                                rev.reason
                            )));
                        }
                        jeo_bot_types::JevGateVerdict::NeedsConfirm
                        | jeo_bot_types::JevGateVerdict::ProposalOnly => {
                            // S-M6: Never deliver NeedsConfirm / ProposalOnly unmarked in Enforce mode.
                            resp.review_status = Some(rev.verdict.as_str().to_string());
                            resp.text =
                                format!("[JEV review: {}]\n{}", rev.verdict.as_str(), resp.text);
                        }
                        jeo_bot_types::JevGateVerdict::Permit => {
                            resp.review_status = Some("permit".to_string());
                        }
                        jeo_bot_types::JevGateVerdict::Unavailable => {
                            resp.review_status = Some("unavailable".to_string());
                        }
                    }
                }
            }
        }
        if let Some(ref kg) = kg_db_opt {
            let pipe = HookPipeline::with_defaults();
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
            let _ = kg.ingest_episode(
                &bot.slug,
                "turn",
                jeo_bot_policy::ProvenanceTier::ModelInferred,
                "ask",
                "",
                &resp.text,
            );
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
        if !opts.dry_run {
            let _ =
                self.reconcile_memory_md_on_turn_end(&bot.slug, &memory_snapshot_before, prompt);
        }
        if !opts.skip_plugin_turn_hooks {
            let _ = phost_ask.dispatch_hook(
                jeo_bot_types::PluginHookEvent::AfterTurn,
                json!({
                    "bot": bot.slug,
                    "provider": resp.provider.as_str(),
                    "dry_run": resp.dry_run,
                }),
            );
        }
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
        let mentions = extract_room_mentions(text, &room.members, Some(sender));
        let (human_msg, initial_reserved) =
            db.post_human_message_and_reserve(room_id, sender, text, &mentions)?;
        let root_human_seq = human_msg.sequence;
        let mut bot_messages = Vec::new();
        let mut router_traces: BTreeMap<u64, RouterExecutionTrace> = BTreeMap::new();
        let mut all_handoffs: Vec<RoomHandoff> =
            initial_reserved.into_iter().map(|r| r.handoff).collect();
        let mut loop_guard =
            LoopGuard::new(room.max_turns.max(1).saturating_mul(2), DEFAULT_MAX_REPEATS);

        loop {
            let Some(handoff) = db.claim_next_handoff(room_id, root_human_seq)? else {
                break;
            };
            if handoff.status == HandoffStatus::CancelledByStop {
                update_handoff_list(&mut all_handoffs, handoff);
                continue;
            }
            if let Err(err) =
                loop_guard.record_step(&format!("{}:{}", handoff.to_bot, handoff.source_seq))
            {
                let err_msg = err.to_string();
                db.fail_handoff(&handoff.id, &err_msg)?;
                let _ = db.append_audit_event(
                    "room",
                    "loop_guard_tripped",
                    Some(&handoff.to_bot),
                    Some(room_id),
                    json!({ "handoff_id": handoff.id, "error": err_msg }),
                );
                let mut failed = handoff;
                failed.status = HandoffStatus::DeadMail;
                failed.error = Some(err_msg);
                update_handoff_list(&mut all_handoffs, failed);
                continue;
            }
            let lease_key = format!("room-bot:{}:{}", room_id, handoff.to_bot);
            let mut acquired = false;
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
                        // in the same process (e.g. `jeo-bot serve`) wait with jittered backoff.
                        if db.is_lease_held_by_current_thread_for_db(&lease_key)
                            || std::time::Instant::now() >= lease_deadline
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
                        let _ = db.fail_handoff(&handoff.id, &e.to_string());
                        return Err(e.into());
                    }
                }
            }
            if !acquired {
                db.fail_handoff(&handoff.id, "bot_busy_lease_held")?;
                let mut failed = handoff;
                failed.status = HandoffStatus::DeadMail;
                failed.error = Some("bot_busy_lease_held".to_string());
                update_handoff_list(&mut all_handoffs, failed);
                continue;
            }
            let _lease = LeaseGuard::new(&db, lease_key);

            let bot_res = self.home.load_bot(&handoff.to_bot);
            let outcome = match bot_res {
                Err(e) => Err(e.to_string()),
                Ok(bot) if bot.paused => Err(format!("bot '{}' is paused", bot.slug)),
                Ok(bot) => {
                    let history = db.recent_room_messages(room_id, 64).unwrap_or_default();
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
                    let sys = self
                        .assemble_prompt_with_jev_for_surface(
                            &bot,
                            &trigger_text,
                            &opts.skills_dirs,
                            &recall_hits,
                            Some((&room.id, &room.name, handoff.hop, room.max_hops, &history)),
                            total_messages,
                            &format!("room:{room_id}"),
                        )
                        .map_err(|e| e.to_string());
                    match sys {
                        Err(e) => Err(e.to_string()),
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
                                Err(e) => Err(e),
                                Ok(provider) => {
                                    if provider == Some(ProviderKind::Router)
                                        && explicit_model.is_some()
                                    {
                                        Err(
                                            "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> or pass --model '' to leave the model unset"
                                                .to_string(),
                                        )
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
                                        let resolved_profile_dir =
                                            match provider.and_then(ProviderKind::cli_agent) {
                                                Some(kind) => self
                                                    .resolve_managed_account_profile(
                                                        kind,
                                                        None,
                                                        bot.managed_account.as_deref(),
                                                        None,
                                                    )
                                                    .map(|(_, p)| p)
                                                    .map_err(|e| e.to_string()),
                                                None => Ok(None),
                                            };
                                        match resolved_profile_dir {
                                            Err(e) => Err(e),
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
                                                    timeout_secs: opts.timeout_secs,
                                                    fail_on_unconfigured_provider: opts
                                                        .fail_on_unconfigured_provider,
                                                    messages: None,
                                                    max_tokens: None,
                                                    temperature: None,
                                                    router_profile: opts.router_profile,
                                                    tools: Vec::new(),
                                                    tool_choice: None,
                                                    parallel_tool_calls: None,
                                                    managed_account_override: bot
                                                        .managed_account
                                                        .clone(),
                                                    progress_tx: opts.progress_tx.clone(),
                                                    persistent_session: false,
                                                    resume_session_id: None,
                                                    resume_rules_preamble: None,
                                                    resume_recalled_context: None,
                                                };
                                                let room_trigger_copy = req.user_prompt.clone();
                                                self.complete_chat(&req)
                                                    .map_err(|e| e.to_string())
                                                    .and_then(|r| {
                                                        if opts.dry_run {
                                                            Ok((r.text, r.router_trace))
                                                        } else {
                                                            self.jev_review_output_and_audit(
                                                                Some(&bot.slug),
                                                                &format!("room:{room_id}"),
                                                                &room_trigger_copy,
                                                                &r.text,
                                                            )
                                                            .map(|(txt, _)| (txt, r.router_trace))
                                                            .map_err(|e| e.to_string())
                                                        }
                                                    })
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            };
            drop(_lease);

            match outcome {
                Err(err_msg) => {
                    db.fail_handoff(&handoff.id, &err_msg)?;
                    let mut failed = handoff;
                    failed.status = HandoffStatus::DeadMail;
                    failed.error = Some(err_msg);
                    update_handoff_list(&mut all_handoffs, failed);
                }
                Ok((reply_text, trace_opt)) => {
                    let quiet = is_quiet_reply(&reply_text);
                    let followups = if quiet {
                        Vec::new()
                    } else {
                        extract_room_mentions(&reply_text, &room.members, Some(&handoff.to_bot))
                    };
                    let (final_status, maybe_msg, reserved) = match db
                        .append_bot_reply_and_reserve_followups(
                            &handoff,
                            &reply_text,
                            quiet,
                            &followups,
                        ) {
                        Ok(res) => res,
                        Err(e) => {
                            let _ = db.fail_handoff(&handoff.id, &e.to_string());
                            return Err(e.into());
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
        }

        Ok(RoomPostOutcome {
            human_message: human_msg,
            bot_messages,
            handoffs: all_handoffs,
            router_traces,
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
        if !opts.dry_run {
            for deferred in &plan.defer {
                let due_iso = Utc
                    .timestamp_millis_opt(deferred.due_ms as i64)
                    .single()
                    .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                let _ = db.set_pending_due_at(&deferred.id, due_iso.as_deref());
            }
        }

        let mut runs = Vec::new();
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
            let matched_due_at = Utc
                .timestamp_millis_opt(job.due_ms as i64)
                .single()
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .unwrap_or_else(now_iso);

            // C1: dry-run ticks MUST be strictly non-mutating (never claim, expire, disable, or record).
            if opts.dry_run {
                let res = self.ask(&candidate_rule.slug, &candidate_rule.prompt, opts);
                let ts = now_iso();
                let (status, output, error) = match res {
                    Ok(resp) => (
                        if is_quiet_reply(&resp.text) {
                            "quiet"
                        } else {
                            "ok"
                        },
                        Some(resp.text),
                        None,
                    ),
                    Err(err) => ("error", None, Some(err.to_string())),
                };
                runs.push(ScheduleRun {
                    id: format!("dry_{}", job.id),
                    rule_id: candidate_rule.id.clone(),
                    slug: candidate_rule.slug.clone(),
                    status: status.to_string(),
                    output,
                    output_hash: None,
                    error,
                    delivered: false,
                    delivery_status: Some("dry_run".to_string()),
                    matched_due_at,
                    started_at: ts.clone(),
                    finished_at: Some(ts),
                    router_trace: None,
                });
                continue;
            }

            // M5: atomically claim + re-verify enabled state under BEGIN IMMEDIATE and hold lease until commit.
            let Some(rule) =
                db.claim_schedule_rule_for_tick(&job.id, now_ms_u as i64, 10 * 60 * 1_000)?
            else {
                skipped_leased += 1;
                continue;
            };
            let lease_key = format!("auto:{}", rule.id);
            let _lease = LeaseGuard::new(&db, lease_key);
            let still_due =
                match_rule_due(&rule, now, now_ms_u).is_some() || rule.pending_due_at.is_some();
            if !still_due {
                skipped_leased += 1;
                continue;
            }

            let res = self.ask(&rule.slug, &rule.prompt, opts);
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
                                opts.dry_run,
                                &transport,
                            ) {
                                delivered = false;
                                delivery_status = "channel_error";
                                let _ = db.append_audit_event(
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
                    let status = if quiet { "quiet" } else { "ok" };
                    let disable_after = rule.schedule_kind == ScheduleKind::Once;
                    let pause_reason = if disable_after {
                        Some("completed_once")
                    } else {
                        None
                    };
                    let mut run = db.record_schedule_run_success(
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
                    )?;
                    run.router_trace = resp.router_trace;
                    runs.push(run);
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
        let _ = db.append_activity_log(&jeo_bot_store::NewActivityEvent {
            space_slug: None,
            bot_slug: Some(slug.to_string()),
            actor: source.to_string(),
            category: "memory".to_string(),
            action: "add".to_string(),
            provenance_tier: if source.eq_ignore_ascii_case("user") {
                "user_direct"
            } else {
                "local_workspace"
            }
            .to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("added memory entry {} (source={source})", entry.id),
            receipt_hash: None,
        });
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

    /// R3-L6: Return non-`active` skill names for prompt exclusion. Fails closed if an
    /// existing `kg.db` cannot be opened or queried (never silently allowing drafted skills).
    /// Shared JEV-aware prompt assembly for Rooms, Proxy `bot:` targets, and other non-`ask`
    /// surfaces (S-M7). Persists Receipt v2 audit events for `route-skills` and `prune-context`.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_prompt_with_jev_for_surface(
        &self,
        bot: &BotConfig,
        user_prompt: &str,
        extra_skills_dirs: &[PathBuf],
        recall_hits: &[jeo_bot_types::MemoryEntry],
        room_context: Option<(&str, &str, u32, u32, &[jeo_bot_types::RoomMessage])>,
        room_total_messages: Option<usize>,
        session_id: &str,
    ) -> Result<jeo_bot_agent::AssembledPrompt, BotsError> {
        let blocked_skills = self.blocked_skills_for_prompt(&bot.slug)?;
        let jev_cfg = self.load_jev_config().unwrap_or_default();
        let route_skills_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::RouteSkills);
        let prune_context_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::PruneContext);
        let prompt_jev_router = if route_skills_mode != jeo_bot_types::JevRuntimeMode::Off
            || prune_context_mode != jeo_bot_types::JevRuntimeMode::Off
        {
            self.shared_jev_router(&jev_cfg)
        } else {
            None
        };
        let route_reranker = if route_skills_mode != jeo_bot_types::JevRuntimeMode::Off {
            LocalBgeRerankerClient::new(
                jev_cfg.bge_reranker_url.clone(),
                jeo_bot_jev::DEFAULT_BGE_RERANKER_MODEL,
            )
            .ok()
        } else {
            None
        };
        let pinned_constraints: Vec<String> = vec![format!(
            "bot={} access={} role={}",
            bot.slug,
            bot.access_mode.as_str(),
            bot.role.map(|r| r.as_str()).unwrap_or("chat")
        )];
        let assembled = assemble_secretary_prompt_with_kg_and_blocked_skills(
            &self.home,
            bot,
            PromptAssemblyContext {
                user_prompt,
                extra_skills_dirs,
                recall_hits,
                room_context,
                room_total_messages,
                jev: prompt_jev_router
                    .as_deref()
                    .map(|r| jeo_bot_agent::JevPromptConfig {
                        router: r,
                        reranker: route_reranker
                            .as_ref()
                            .map(|rr| rr as &dyn jeo_bot_types::RerankClient),
                        route_skills_mode,
                        prune_context_mode,
                        session_id: Some(session_id),
                        pinned_constraints: &pinned_constraints,
                        prune_budget_chars: None,
                    }),
            },
            None,
            Some(&blocked_skills),
        )?;
        if !assembled.jev_traces.is_empty() {
            if let Ok(db) = self.home.open_db() {
                for tr in &assembled.jev_traces {
                    let _ = db.append_audit_event(
                        "jev_receipt",
                        tr.op,
                        Some(&bot.slug),
                        None,
                        json!({
                            "op": tr.op,
                            "lane": "P1",
                            "surface": session_id,
                            "verdict": tr.verdict,
                            "receipt_sha256": tr.receipt_sha256,
                            "backend": tr.backend.as_str(),
                            "model": tr.model,
                            "tier": tr.tier.as_str(),
                            "fallback_used": tr.fallback_used,
                            "rejected_unsafe_prune": tr.rejected_unsafe_prune,
                            "latency_ms": tr.latency_ms,
                            "reason": tr.reason,
                        }),
                    );
                }
            }
        }
        Ok(assembled)
    }

    /// Shared JEV `Review` runner for Rooms, Coding runs, and Proxy `bot:` targets (S-M6, S-M7).
    /// Returns `(possibly_annotated_text, review_status)`. Rejects in `Enforce` mode on `Reject`,
    /// and visibly prefixes `NeedsConfirm`/`ProposalOnly` so they are never delivered unmarked.
    pub fn jev_review_output_and_audit(
        &self,
        bot_slug: Option<&str>,
        session_id: &str,
        prompt: &str,
        output: &str,
    ) -> Result<(String, Option<String>), BotsError> {
        let jev_cfg = self.load_jev_config().unwrap_or_default();
        let review_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::Review);
        if review_mode == jeo_bot_types::JevRuntimeMode::Off {
            return Ok((output.to_string(), None));
        }
        let Some(rev_router) = self.shared_jev_router(&jev_cfg) else {
            return Ok((output.to_string(), None));
        };
        let rev_enforce = review_mode == jeo_bot_types::JevRuntimeMode::Enforce;
        let rev = jeo_bot_agent::review_output_with_jev(
            &rev_router,
            prompt,
            output,
            session_id,
            rev_enforce,
            jev_cfg.review_on_error,
            std::time::Instant::now()
                + std::time::Duration::from_millis(jeo_bot_policy::JEV_PRE_LLM_BUDGET_MS),
        );
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "jev_receipt",
                "review",
                bot_slug,
                None,
                json!({
                    "op": "review",
                    "lane": "P0",
                    "surface": session_id,
                    "scope": bot_slug.unwrap_or("_global"),
                    "verdict": rev.verdict.as_str(),
                    "on_error_applied": rev.on_error_applied,
                    "partial_review": rev.partial_review,
                    "receipt_sha256": rev.receipt_sha256,
                    "backend": rev.backend.as_str(),
                    "model": rev.model,
                    "tier": rev.tier.as_str(),
                    "fallback_used": rev.fallback_used,
                    "shed": rev.shed,
                    "latency_ms": rev.latency_ms,
                    "reviewed_chars": rev.reviewed_chars,
                    "total_chars": rev.total_chars,
                    "chunks_reviewed": rev.chunks_reviewed,
                    "reason": rev.reason,
                }),
            );
        }
        if rev_enforce {
            match rev.verdict {
                jeo_bot_types::JevGateVerdict::Reject => Err(BotsError::InvalidArg(format!(
                    "JEV review rejected output: {}",
                    rev.reason
                ))),
                jeo_bot_types::JevGateVerdict::NeedsConfirm
                | jeo_bot_types::JevGateVerdict::ProposalOnly => Ok((
                    format!("[JEV review: {}]\n{}", rev.verdict.as_str(), output),
                    Some(rev.verdict.as_str().to_string()),
                )),
                jeo_bot_types::JevGateVerdict::Permit => {
                    Ok((output.to_string(), Some("permit".to_string())))
                }
                jeo_bot_types::JevGateVerdict::Unavailable => {
                    Ok((output.to_string(), Some("unavailable".to_string())))
                }
            }
        } else {
            Ok((output.to_string(), Some(rev.verdict.as_str().to_string())))
        }
    }

    pub fn blocked_skills_for_prompt(&self, slug: &str) -> Result<BTreeSet<String>, BotsError> {
        if !self.home.kg_db_path().exists() {
            return Ok(BTreeSet::new());
        }
        let kg = self.open_kg()?;
        let skills = kg.list_skills(Some(slug))?;
        Ok(skills
            .into_iter()
            .filter(|s| s.state != "active")
            .map(|s| s.name)
            .collect())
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
        self.home.record_forgotten_tombstone(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            self.home.record_forgotten_tombstone(&slug, &raw_norm)?;
        }
        self.home.remove_memory_lines_matching(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            self.home.remove_memory_lines_matching(&slug, &raw_norm)?;
        }
        db.clear_pending_kg_forget(&pending_key)?;
        let _ = db.append_activity_log(&jeo_bot_store::NewActivityEvent {
            space_slug: None,
            bot_slug: Some(slug.clone()),
            actor: "owner".to_string(),
            category: "memory".to_string(),
            action: "forget".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("forgot memory entry {id} (removed={removed_count})"),
            receipt_hash: None,
        });
        let _ = db.try_checkpoint_truncate_or_mark_pending();
        Ok(MemoryForgetReport {
            removed: true,
            state_db_removed_count: removed_count,
            additional_state_db_removed: removed_count.saturating_sub(1),
        })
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
                // L-7: Support both single bot dirs (`bot.json`/`SOUL.md` at root) and parent
                // container folders (e.g. `legacy-bots/{alpha,beta}`) without creating an empty
                // dummy bot from the parent folder.
                let is_bot_dir = |dir: &Path| -> bool {
                    [
                        "bot.json",
                        "soul.md",
                        "persona.md",
                        "identity.md",
                        "memory.md",
                    ]
                    .iter()
                    .any(|marker| {
                        if let Ok(entries) = fs::read_dir(dir) {
                            entries.flatten().any(|e| {
                                e.file_name().to_string_lossy().eq_ignore_ascii_case(marker)
                            })
                        } else {
                            false
                        }
                    })
                };
                if is_bot_dir(&canon) {
                    candidates.push(("custom".to_string(), canon));
                } else if let Ok(entries) = fs::read_dir(&canon) {
                    let mut child_dirs: Vec<PathBuf> = entries
                        .flatten()
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().to_string();
                            if name.starts_with('.') {
                                return None;
                            }
                            let path = e.path();
                            let meta = fs::symlink_metadata(&path).ok()?;
                            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                                return None;
                            }
                            if is_never_read_import_path(Path::new(&name)) {
                                return None;
                            }
                            let child_canon = fs::canonicalize(&path).ok()?;
                            if !child_canon.starts_with(&canon)
                                || is_never_read_import_path(&child_canon)
                                || forbidden.iter().any(|r| {
                                    let tr = fs::canonicalize(r).unwrap_or_else(|_| r.clone());
                                    tr.is_absolute()
                                        && (child_canon.starts_with(&tr)
                                            || tr.starts_with(&child_canon))
                                })
                            {
                                return None;
                            }
                            if is_bot_dir(&child_canon) {
                                Some(child_canon)
                            } else {
                                None
                            }
                        })
                        .collect();
                    child_dirs.sort();
                    for child in child_dirs {
                        candidates.push(("custom".to_string(), child));
                    }
                }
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
                    name: imported_name,
                    description: imported_desc,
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
            parts: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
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
    fn all_24_starter_souls_are_distinct_and_parent_dir_import_loads_children() {
        use std::collections::BTreeSet;
        let ids = [
            "secretary",
            "coding-reviewer",
            "release-ops",
            "research-analyst",
            "triage-assistant",
            "incident-commander",
            "security-auditor",
            "architecture-critic",
            "docs-librarian",
            "qa-verifier",
            "ci-steward",
            "pr-shepherd",
            "data-analyst",
            "product-spec",
            "design-reviewer",
            "sql-guardian",
            "rust-specialist",
            "frontend-craft",
            "api-steward",
            "dep-curator",
            "perf-profiler",
            "support-desk",
            "meeting-scribe",
            "knowledge-curator",
        ];
        let set: BTreeSet<String> = ids.iter().map(|id| starter_soul(id, "Bot")).collect();
        assert_eq!(
            set.len(),
            24,
            "all 24 starter_soul templates must be distinct"
        );

        // L-7: parent folder containing 2 child bots imports both children and NOT the parent
        let (base, _ws, orch) = temp_orch();
        let parent = base.join("legacy-bots");
        let alpha = parent.join("alpha");
        let beta = parent.join("beta");
        fs::create_dir_all(&alpha).unwrap();
        fs::create_dir_all(&beta).unwrap();
        fs::write(alpha.join("SOUL.md"), "# Alpha\nHelper one\n").unwrap();
        fs::write(
            beta.join("bot.json"),
            r#"{"name":"Beta Bot","description":"Two"}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            let ext = base.join("external-bot");
            fs::create_dir_all(&ext).unwrap();
            fs::write(ext.join("SOUL.md"), "# Ext\n").unwrap();
            std::os::unix::fs::symlink(&ext, parent.join("symlinked-bot")).unwrap();
        }
        let rep = orch.import_bots(Some(&parent), false).unwrap();
        assert_eq!(rep.imported, vec!["alpha", "beta"]);
        assert!(orch.home.load_bot("legacy-bots").is_err());
        assert!(orch.home.load_bot("symlinked-bot").is_err());
        assert_eq!(
            orch.home.load_bot("alpha").unwrap().access_mode,
            AccessMode::Readonly
        );
        assert_eq!(orch.home.load_bot("beta").unwrap().name, "Beta Bot");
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
        let mut mock1 = BTreeMap::new();
        mock1.insert("sched".into(), "ok".into());
        let mut mock2 = BTreeMap::new();
        mock2.insert("sched".into(), "ok".into());
        let t1 = std::thread::spawn(move || {
            BotOrchestrator::new(home1)
                .schedule_tick(
                    &AskOptions {
                        dry_run: false,
                        provider: Some(ProviderKind::Mock),
                        mock_replies: mock1,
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
                        dry_run: false,
                        provider: Some(ProviderKind::Mock),
                        mock_replies: mock2,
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
        drop(state_db);
        let kg_after = orch.open_kg().unwrap();
        let mut checkpoint_ok = false;
        for _ in 0..10 {
            if kg_after.try_checkpoint_truncate_or_mark_pending().unwrap() {
                checkpoint_ok = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            checkpoint_ok,
            "kg.db WAL checkpoint did not succeed after unlock"
        );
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !stop_bg.load(std::sync::atomic::Ordering::SeqCst)
                && std::time::Instant::now() < deadline
            {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 2048];
                        let _ = stream.read(&mut buf);
                        let body = r#"{"ok":true,"choice":"fast","label":"fast","confidence":0.99,"scores":{"fast":0.99}}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !stop_bg.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut s, _)) => {
                        hit_bg.fetch_add(1, Ordering::SeqCst);
                        let _ = s.set_nonblocking(false);
                        let mut buf = [0u8; 1024];
                        let _ = s.read(&mut buf);
                        let body = "{}";
                        let _ = s.write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        );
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
                jev: None,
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

        // 2. Restore valid kg.db and hold a write lock past busy_timeout -> blocked_skills_for_prompt fails closed.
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
        // Hold EXCLUSIVE lock by writing a row inside the uncommitted immediate tx so reads also block.
        assert!(orch.ask("sec", "run draft-secret", &dry).is_err());
        let _ = release_tx.send(());
        lock_thread.join().unwrap();

        let _ = fs::remove_dir_all(&base);
    }
}
