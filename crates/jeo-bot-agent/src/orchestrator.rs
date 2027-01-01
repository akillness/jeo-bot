//! Dedicated Agent Orchestration Layer separating fast structured JEV routing
//! from tool execution, CUA gating, todo/schedule persistence, live step telemetry,
//! failure classification, recovery steering, and grounded response synthesis.

use crate::cua::{CuaActionRequest, CuaExecutionPipeline};
use jeo_bot_jev::serde_json::{self, json, Value};
use jeo_bot_jev::{IntentCapability, RouteIntentDecision};
use jeo_bot_policy::{redact_secrets, CuaSecurityContext};
use jeo_bot_store::{
    AgentRecoveryActionRecord, AgentRunRecord, AgentRunUpdate, AgentStepRecord, StateDb,
};
use jeo_bot_types::CuaConfigFile;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    MissingBinary,
    AuthRefused,
    Timeout,
    PolicyBlocked,
    ToolUnreachable,
    BudgetExceeded,
    LoopHalted,
}

impl FailureClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingBinary => "missing_binary",
            Self::AuthRefused => "auth_refused",
            Self::Timeout => "timeout",
            Self::PolicyBlocked => "policy_blocked",
            Self::ToolUnreachable => "tool_unreachable",
            Self::BudgetExceeded => "budget_exceeded",
            Self::LoopHalted => "loop_halted",
        }
    }
}

pub fn classify_failure(err_msg: &str) -> FailureClass {
    let lower = err_msg.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("deadline") {
        FailureClass::Timeout
    } else if lower.contains("401")
        || lower.contains("403")
        || lower.contains("unauthorized")
        || lower.contains("not logged in")
        || lower.contains("did not accept the key")
        || lower.contains("missing api key")
        || lower.contains("no ai is connected")
        || lower.contains("auth")
    {
        FailureClass::AuthRefused
    } else if lower.contains("no such file")
        || lower.contains("not found") && lower.contains("binary")
        || lower.contains("command not found")
        || lower.contains("missing binary")
        || lower.contains("is not installed")
    {
        FailureClass::MissingBinary
    } else if lower.contains("loop guard") || lower.contains("repeated") || lower.contains("halt") {
        FailureClass::LoopHalted
    } else if lower.contains("budget") || lower.contains("rate limit") || lower.contains("429") {
        FailureClass::BudgetExceeded
    } else if lower.contains("policy")
        || lower.contains("denied")
        || lower.contains("blocked")
        || lower.contains("ssrf")
        || lower.contains("forbidden")
        || lower.contains("needs_confirm")
    {
        FailureClass::PolicyBlocked
    } else {
        FailureClass::ToolUnreachable
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SteerCommand {
    Retry,
    FallbackModel {
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        provider: Option<String>,
    },
    FallbackTool {
        #[serde(default)]
        tool: Option<String>,
    },
    SkipStep,
    RerouteBot {
        bot_slug: String,
    },
    Pause,
    Resume,
    Cancel,
    ApplyOwnerDecision {
        #[serde(default)]
        choice_index: usize,
        #[serde(default = "default_true")]
        approved: bool,
    },
}

fn default_true() -> bool {
    true
}

impl SteerCommand {
    pub const fn action_name(&self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::FallbackModel { .. } => "fallback_model",
            Self::FallbackTool { .. } => "fallback_tool",
            Self::SkipStep => "skip_step",
            Self::RerouteBot { .. } => "reroute_bot",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Cancel => "cancel",
            Self::ApplyOwnerDecision { .. } => "apply_owner_decision",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTelemetryEvent {
    pub event_type: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<u64>,
    pub step_index: i64,
    pub step_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_subagent: Option<String>,
    pub elapsed_ms: u64,
    pub mascot_state: String,
    pub speech: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_steer_actions: Vec<String>,
}

pub trait StepTelemetryPublisher: Send + Sync {
    fn publish(&self, event: AgentTelemetryEvent);
}

#[derive(Debug, Default)]
pub struct NoopTelemetryPublisher;

impl StepTelemetryPublisher for NoopTelemetryPublisher {
    fn publish(&self, _event: AgentTelemetryEvent) {}
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDispatchOutcome {
    pub tool_name: String,
    pub output_redacted: String,
    pub latency_ms: u64,
    pub receipt_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentDispatchRequest {
    pub bot_slug: String,
    pub prompt: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub tool_override: Option<String>,
    #[serde(default)]
    pub model_override: Option<String>,
    #[serde(default)]
    pub provider_override: Option<String>,
    #[serde(default)]
    pub force_capability: Option<IntentCapability>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub owner_confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentDispatchAccepted {
    pub run_id: String,
    pub initial_intent: RouteIntentDecision,
    pub state: String,
    pub steps: Vec<AgentStepRecord>,
    pub allowed_steer_actions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRunDetail {
    pub run: AgentRunRecord,
    pub steps: Vec<AgentStepRecord>,
    pub recovery_actions: Vec<AgentRecoveryActionRecord>,
    pub allowed_steer_actions: Vec<String>,
}

pub trait AgentExecutionHost: Send + Sync {
    fn open_db(&self) -> Result<StateDb, String>;
    fn route_intent(&self, prompt: &str, bot_slug: &str) -> RouteIntentDecision;
    fn invoke_tool(
        &self,
        bot_slug: &str,
        target: &str,
        prompt: &str,
    ) -> Result<ToolDispatchOutcome, String>;
    fn delegate_team(&self, bot_slug: &str, prompt: &str) -> Result<String, String>;
    fn synthesize_reply(
        &self,
        bot_slug: &str,
        prompt: &str,
        context: &str,
        model_override: Option<&str>,
        provider_override: Option<&str>,
        dry_run: bool,
    ) -> Result<String, String>;
    fn cua_config(&self) -> CuaConfigFile {
        CuaConfigFile::default()
    }
    fn bot_cua_attached(&self) -> bool {
        false
    }
}

pub struct RecoveryController;

impl RecoveryController {
    pub fn classify(err_msg: &str) -> FailureClass {
        classify_failure(err_msg)
    }

    pub fn allowed_actions_for(state: &str) -> Vec<String> {
        match state {
            "failed" => vec![
                "retry",
                "fallback_model",
                "fallback_tool",
                "skip_step",
                "reroute_bot",
                "cancel",
            ],
            "blocked" | "needs_confirm" => {
                vec!["apply_owner_decision", "skip_step", "reroute_bot", "cancel"]
            }
            "paused" => vec!["resume", "skip_step", "cancel"],
            "running" | "queued" => vec!["pause", "cancel"],
            _ => Vec::new(),
        }
        .into_iter()
        .map(str::to_string)
        .collect()
    }
}

pub struct ToolDispatcher;

impl ToolDispatcher {
    pub fn parse_todo_from_prompt(prompt: &str) -> (String, String) {
        let trimmed = prompt.trim();
        let mut title = trimmed.to_string();
        for prefix in [
            "투두에 추가해줘",
            "투두 추가해줘",
            "투두에 추가",
            "할일에 추가해줘",
            "할 일에 추가해줘",
            "할 일 추가",
            "add todo:",
            "add todo",
            "todo:",
            "to-do:",
            "add task:",
            "remember to",
        ] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let candidate =
                    rest.trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '·'));
                if !candidate.is_empty() {
                    title = candidate.to_string();
                    break;
                }
            } else if trimmed.len() >= prefix.len()
                && trimmed.is_char_boundary(prefix.len())
                && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix)
            {
                let candidate = trimmed[prefix.len()..]
                    .trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '·'));
                if !candidate.is_empty() {
                    title = candidate.to_string();
                    break;
                }
            }
        }
        let body = if title == trimmed {
            String::new()
        } else {
            trimmed.to_string()
        };
        (title.chars().take(140).collect(), body)
    }

    pub fn parse_schedule_from_prompt(prompt: &str) -> (String, String) {
        let lower = prompt.to_ascii_lowercase();
        let (kind, trigger) = if lower.contains("every hour")
            || prompt.contains("매시간")
            || lower.contains("1h")
        {
            ("interval", "1h")
        } else if lower.contains("every day") || prompt.contains("매일") || lower.contains("daily")
        {
            ("daily", "09:00")
        } else if lower.contains("cron") {
            ("cron", "0 9 * * *")
        } else {
            ("interval", "1h")
        };
        (format!("{kind}:{trigger}"), prompt.trim().to_string())
    }
}

pub struct ResponseSynthesizer;

impl ResponseSynthesizer {
    pub fn synthesize(
        host: &dyn AgentExecutionHost,
        req: &AgentDispatchRequest,
        context: &str,
    ) -> Result<String, String> {
        host.synthesize_reply(
            &req.bot_slug,
            &req.prompt,
            context,
            req.model_override.as_deref(),
            req.provider_override.as_deref(),
            req.dry_run,
        )
    }
}

pub struct AgentOrchestrationLayer {
    host: Arc<dyn AgentExecutionHost>,
    telemetry: Arc<dyn StepTelemetryPublisher>,
}

type StepExecOutcome = Result<(String, Option<String>, Option<String>), (String, String)>;

impl AgentOrchestrationLayer {
    pub fn new(
        host: Arc<dyn AgentExecutionHost>,
        telemetry: Arc<dyn StepTelemetryPublisher>,
    ) -> Self {
        Self { host, telemetry }
    }

    fn emit(&self, ev: AgentTelemetryEvent) {
        self.telemetry.publish(ev);
    }

    /// Create an `agent_runs` record and record step 0 (`route_intent`).
    pub fn begin_dispatch(
        &self,
        req: &AgentDispatchRequest,
    ) -> Result<AgentDispatchAccepted, String> {
        let start = Instant::now();
        let mut decision = self.host.route_intent(&req.prompt, &req.bot_slug);
        if let Some(forced) = req.force_capability {
            decision.capability = forced;
            decision.escalate_to_llm = false;
            decision.reason = "explicit_capability_override".to_string();
        }
        let intent_json = serde_json::to_string(&decision).map_err(|e| e.to_string())?;
        let db = self.host.open_db()?;
        let run = db
            .create_agent_run(
                req.session_id.as_deref(),
                &req.bot_slug,
                "running",
                &intent_json,
            )
            .map_err(|e| e.to_string())?;
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let safe_prompt = redact_secrets(&req.prompt).text;
        let step0 = db
            .append_agent_step(
                &run.id,
                0,
                "route_intent",
                decision.capability.as_str(),
                &json!({ "prompt": safe_prompt }).to_string(),
                Some(&intent_json),
                "completed",
                elapsed_ms as i64,
                Some(&decision.receipt_sha256),
            )
            .map_err(|e| e.to_string())?;
        let allowed = RecoveryController::allowed_actions_for(&run.state);
        self.emit(AgentTelemetryEvent {
            event_type: "agent_step_started".to_string(),
            run_id: run.id.clone(),
            task_id: None,
            step_index: 0,
            step_name: format!("route:{}", decision.capability.as_str()),
            active_tool: None,
            active_subagent: None,
            elapsed_ms,
            mascot_state: "thinking".to_string(),
            speech: format!("Routing via Jev · {}", decision.capability.as_str()),
            error_code: None,
            allowed_steer_actions: allowed.clone(),
        });
        Ok(AgentDispatchAccepted {
            run_id: run.id,
            initial_intent: decision,
            state: run.state,
            steps: vec![step0],
            allowed_steer_actions: allowed,
        })
    }

    /// Execute the routed step(s) for an existing `agent_runs` record.
    pub fn execute_run(
        &self,
        run_id: &str,
        req: &AgentDispatchRequest,
        decision: &RouteIntentDecision,
    ) -> Result<AgentRunDetail, String> {
        let start = Instant::now();
        let db = self.host.open_db()?;
        let _ = db.update_agent_run(
            run_id,
            AgentRunUpdate {
                state: Some("running"),
                active_step_idx: Some(1),
                ..Default::default()
            },
        );
        let safe_prompt = redact_secrets(&req.prompt).text;
        let outcome: StepExecOutcome = match decision.capability {
            IntentCapability::TodoItem => {
                let (title, body) = ToolDispatcher::parse_todo_from_prompt(&req.prompt);
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_tool_call".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: "todo_item".to_string(),
                    active_tool: Some("todo_items".to_string()),
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "responding".to_string(),
                    speech: format!("Adding todo: {title}"),
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
                match db.create_todo_item(&req.bot_slug, &title, &body, None, Some(run_id)) {
                    Ok(todo) => {
                        let out_json = serde_json::to_string(&todo).unwrap_or_default();
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "todo_item",
                            "todo_items",
                            &json!({ "title": title, "prompt": safe_prompt }).to_string(),
                            Some(&out_json),
                            "completed",
                            start.elapsed().as_millis() as i64,
                            Some(&decision.receipt_sha256),
                        );
                        let summary = format!("Added todo '{}' (id={}).", todo.title, todo.id);
                        Ok((summary, Some("todo_items".to_string()), None))
                    }
                    Err(e) => Err((e.to_string(), "tool_unreachable".to_string())),
                }
            }
            IntentCapability::ScheduleAutomation => {
                let (trigger, prompt_body) =
                    ToolDispatcher::parse_schedule_from_prompt(&req.prompt);
                let kind = trigger.split(':').next().unwrap_or("interval");
                let spec = trigger.split(':').skip(1).collect::<Vec<_>>().join(":");
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_tool_call".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: "schedule_automation".to_string(),
                    active_tool: Some("automations_v2".to_string()),
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "responding".to_string(),
                    speech: format!("Creating schedule · {trigger}"),
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
                match db.create_automation_v2(&req.bot_slug, kind, &spec, None, &prompt_body, None)
                {
                    Ok(rec) => {
                        let out_json = serde_json::to_string(&rec).unwrap_or_default();
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "schedule_automation",
                            "automations_v2",
                            &json!({ "kind": kind, "trigger_spec": spec, "prompt": safe_prompt })
                                .to_string(),
                            Some(&out_json),
                            "completed",
                            start.elapsed().as_millis() as i64,
                            Some(&decision.receipt_sha256),
                        );
                        let summary = format!("Created automation '{}' ({kind}:{spec}).", rec.id);
                        Ok((summary, Some("automations_v2".to_string()), None))
                    }
                    Err(e) => Err((e.to_string(), "tool_unreachable".to_string())),
                }
            }
            IntentCapability::BrowserCua => {
                let cua_cfg = self.host.cua_config();
                let mut pipeline =
                    CuaExecutionPipeline::new(cua_cfg.max_steps.max(1), cua_cfg.max_repeats.max(1));
                let cua_req = CuaActionRequest {
                    action: "browser_inspect".to_string(),
                    chord: None,
                    text: Some(safe_prompt.clone()),
                    target_fingerprint: None,
                    ctx: CuaSecurityContext::default(),
                    owner_confirmed: req.owner_confirmed,
                    session_id: req.session_id.clone().unwrap_or_else(|| run_id.to_string()),
                };
                let bot_stub = jeo_bot_types::BotConfig {
                    version: 1,
                    slug: req.bot_slug.clone(),
                    name: req.bot_slug.clone(),
                    description: String::new(),
                    avatar: None,
                    access_mode: jeo_bot_types::AccessMode::Readonly,
                    workspace: String::new(),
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
                    template_id: None,
                    imported_from: None,
                    created_at: String::new(),
                    updated_at: String::new(),
                };
                let verdict = pipeline.evaluate_action(
                    &bot_stub,
                    &cua_cfg,
                    &cua_req,
                    None,
                    Instant::now() + std::time::Duration::from_millis(250),
                );
                let driver_attached = self.host.bot_cua_attached();
                let (error_code, message) = if !cua_cfg.enabled || !driver_attached {
                    (
                            "cua_driver_unattached",
                            "Browser/CUA request gated by CuaExecutionPipeline and parked (no Stage-2 driver attached).",
                        )
                } else if verdict.needs_confirm {
                    (
                        "needs_confirm",
                        "Browser/CUA action requires explicit owner approval.",
                    )
                } else {
                    (
                        "policy_blocked",
                        "Browser/CUA action blocked by security policy.",
                    )
                };
                let verdict_json = serde_json::to_string(&verdict).unwrap_or_default();
                let _ = db.append_agent_step(
                    run_id,
                    1,
                    "browser_cua",
                    "cua_pipeline",
                    &json!({ "prompt": safe_prompt }).to_string(),
                    Some(&verdict_json),
                    "blocked",
                    start.elapsed().as_millis() as i64,
                    if verdict.receipt_sha256.len() == 64 {
                        Some(verdict.receipt_sha256.as_str())
                    } else {
                        Some(decision.receipt_sha256.as_str())
                    },
                );
                let _ = db.update_agent_run(
                    run_id,
                    AgentRunUpdate {
                        state: Some("blocked"),
                        active_step_idx: Some(1),
                        active_tool: Some(Some("cua_pipeline")),
                        error_code: Some(Some(error_code)),
                        error_text: Some(Some(message)),
                        finished: false,
                        ..Default::default()
                    },
                );
                let allowed = RecoveryController::allowed_actions_for("blocked");
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_blocked".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: "browser_cua".to_string(),
                    active_tool: Some("cua_pipeline".to_string()),
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "alert".to_string(),
                    speech: message.to_string(),
                    error_code: Some(error_code.to_string()),
                    allowed_steer_actions: allowed,
                });
                return self.get_run_detail(run_id);
            }
            IntentCapability::ToolCall => {
                let target = req
                    .tool_override
                    .clone()
                    .or_else(|| decision.tool_candidates.first().cloned())
                    .unwrap_or_else(|| "workspace_inspect".to_string());
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_tool_call".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: format!("tool:{target}"),
                    active_tool: Some(target.clone()),
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "responding".to_string(),
                    speech: format!("Calling tool · {target}"),
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
                match self.host.invoke_tool(&req.bot_slug, &target, &req.prompt) {
                    Ok(tool_out) => {
                        let safe_out = redact_secrets(&tool_out.output_redacted).text;
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "tool_call",
                            &tool_out.tool_name,
                            &json!({ "target": target, "prompt": safe_prompt }).to_string(),
                            Some(&json!({ "output": safe_out }).to_string()),
                            "completed",
                            tool_out.latency_ms as i64,
                            tool_out
                                .receipt_sha256
                                .as_deref()
                                .or(Some(&decision.receipt_sha256)),
                        );
                        let reply = ResponseSynthesizer::synthesize(
                            &*self.host,
                            req,
                            &format!("Tool '{}' returned: {}", tool_out.tool_name, safe_out),
                        )
                        .unwrap_or_else(|_| {
                            format!("Tool '{}' output: {}", tool_out.tool_name, safe_out)
                        });
                        Ok((reply, Some(tool_out.tool_name), None))
                    }
                    Err(err) => {
                        let class = RecoveryController::classify(&err);
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "tool_call",
                            &target,
                            &json!({ "target": target, "prompt": safe_prompt }).to_string(),
                            Some(&json!({ "error": redact_secrets(&err).text }).to_string()),
                            "failed",
                            start.elapsed().as_millis() as i64,
                            Some(&decision.receipt_sha256),
                        );
                        Err((err, class.as_str().to_string()))
                    }
                }
            }
            IntentCapability::SubAgentTeam => {
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_step_progress".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: "sub_agent_team".to_string(),
                    active_tool: None,
                    active_subagent: Some("team".to_string()),
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "thinking".to_string(),
                    speech: "Delegating to team".to_string(),
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
                match self.host.delegate_team(&req.bot_slug, &req.prompt) {
                    Ok(text) => {
                        let safe = redact_secrets(&text).text;
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "sub_agent_team",
                            "team_delegate",
                            &json!({ "prompt": safe_prompt }).to_string(),
                            Some(&json!({ "output": safe }).to_string()),
                            "completed",
                            start.elapsed().as_millis() as i64,
                            Some(&decision.receipt_sha256),
                        );
                        Ok((safe, None, Some("team".to_string())))
                    }
                    Err(err) => {
                        let class = RecoveryController::classify(&err);
                        Err((err, class.as_str().to_string()))
                    }
                }
            }
            IntentCapability::DirectReply => {
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_step_progress".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: "direct_reply".to_string(),
                    active_tool: None,
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "responding".to_string(),
                    speech: "Drafting reply".to_string(),
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
                match ResponseSynthesizer::synthesize(&*self.host, req, "") {
                    Ok(text) => {
                        let safe = redact_secrets(&text).text;
                        let _ = db.append_agent_step(
                            run_id,
                            1,
                            "direct_reply",
                            "llm_synthesizer",
                            &json!({ "prompt": safe_prompt }).to_string(),
                            Some(&json!({ "output": safe }).to_string()),
                            "completed",
                            start.elapsed().as_millis() as i64,
                            Some(&decision.receipt_sha256),
                        );
                        Ok((safe, None, None))
                    }
                    Err(err) => {
                        let class = RecoveryController::classify(&err);
                        Err((err, class.as_str().to_string()))
                    }
                }
            }
        };

        match outcome {
            Ok((reply, active_tool, active_subagent)) => {
                let _ = db.update_agent_run(
                    run_id,
                    AgentRunUpdate {
                        state: Some("completed"),
                        active_step_idx: Some(1),
                        active_tool: Some(active_tool.as_deref()),
                        active_subagent: Some(active_subagent.as_deref()),
                        error_code: Some(None),
                        error_text: Some(None),
                        finished: true,
                        ..Default::default()
                    },
                );
                let speech: String = reply.chars().take(120).collect();
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_completed".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: decision.capability.as_str().to_string(),
                    active_tool,
                    active_subagent,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "done".to_string(),
                    speech,
                    error_code: None,
                    allowed_steer_actions: Vec::new(),
                });
            }
            Err((err, code)) => {
                let safe_err = redact_secrets(&err).text;
                let _ = db.update_agent_run(
                    run_id,
                    AgentRunUpdate {
                        state: Some("failed"),
                        active_step_idx: Some(1),
                        error_code: Some(Some(&code)),
                        error_text: Some(Some(&safe_err)),
                        finished: true,
                        ..Default::default()
                    },
                );
                let allowed = RecoveryController::allowed_actions_for("failed");
                self.emit(AgentTelemetryEvent {
                    event_type: "agent_blocked".to_string(),
                    run_id: run_id.to_string(),
                    task_id: None,
                    step_index: 1,
                    step_name: decision.capability.as_str().to_string(),
                    active_tool: None,
                    active_subagent: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    mascot_state: "alert".to_string(),
                    speech: format!("{code} · needs action"),
                    error_code: Some(code),
                    allowed_steer_actions: allowed,
                });
            }
        }
        self.get_run_detail(run_id)
    }

    pub fn get_run_detail(&self, run_id: &str) -> Result<AgentRunDetail, String> {
        let db = self.host.open_db()?;
        let Some(run) = db.get_agent_run(run_id).map_err(|e| e.to_string())? else {
            return Err(format!("agent_run '{run_id}' not found"));
        };
        let steps = db.list_agent_steps(run_id).map_err(|e| e.to_string())?;
        let recovery_actions = db
            .list_agent_recovery_actions(run_id)
            .map_err(|e| e.to_string())?;
        let allowed_steer_actions = RecoveryController::allowed_actions_for(&run.state);
        Ok(AgentRunDetail {
            run,
            steps,
            recovery_actions,
            allowed_steer_actions,
        })
    }

    pub fn steer_run(
        &self,
        run_id: &str,
        cmd: &SteerCommand,
        actor: &str,
    ) -> Result<AgentRunDetail, String> {
        let db = self.host.open_db()?;
        let Some(run) = db.get_agent_run(run_id).map_err(|e| e.to_string())? else {
            return Err(format!("agent_run '{run_id}' not found"));
        };
        let params_json = serde_json::to_string(cmd).unwrap_or_else(|_| "{}".to_string());
        let (next_state, finished, outcome_label, rerun_req): (
            &str,
            bool,
            &str,
            Option<AgentDispatchRequest>,
        ) = match cmd {
            SteerCommand::Cancel => ("cancelled", true, "cancelled", None),
            SteerCommand::Pause => ("paused", false, "paused", None),
            SteerCommand::SkipStep => ("completed", true, "skipped_step", None),
            SteerCommand::Resume | SteerCommand::Retry => {
                let steps = db.list_agent_steps(run_id).unwrap_or_default();
                let prompt = steps
                    .first()
                    .and_then(|s| serde_json::from_str::<Value>(&s.input_redacted_json).ok())
                    .and_then(|v| v.get("prompt").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                (
                    "running",
                    false,
                    "requeued",
                    Some(AgentDispatchRequest {
                        bot_slug: run.bot_slug.clone(),
                        prompt,
                        session_id: run.session_id.clone(),
                        tool_override: None,
                        model_override: None,
                        provider_override: None,
                        force_capability: None,
                        dry_run: false,
                        owner_confirmed: false,
                    }),
                )
            }
            SteerCommand::FallbackModel { model, provider } => {
                let steps = db.list_agent_steps(run_id).unwrap_or_default();
                let prompt = steps
                    .first()
                    .and_then(|s| serde_json::from_str::<Value>(&s.input_redacted_json).ok())
                    .and_then(|v| v.get("prompt").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                (
                    "running",
                    false,
                    "fallback_model_applied",
                    Some(AgentDispatchRequest {
                        bot_slug: run.bot_slug.clone(),
                        prompt,
                        session_id: run.session_id.clone(),
                        tool_override: None,
                        model_override: model.clone(),
                        provider_override: provider.clone(),
                        force_capability: None,
                        dry_run: false,
                        owner_confirmed: false,
                    }),
                )
            }
            SteerCommand::FallbackTool { tool } => {
                let steps = db.list_agent_steps(run_id).unwrap_or_default();
                let prompt = steps
                    .first()
                    .and_then(|s| serde_json::from_str::<Value>(&s.input_redacted_json).ok())
                    .and_then(|v| v.get("prompt").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                (
                    "running",
                    false,
                    "fallback_tool_applied",
                    Some(AgentDispatchRequest {
                        bot_slug: run.bot_slug.clone(),
                        prompt,
                        session_id: run.session_id.clone(),
                        tool_override: tool.clone(),
                        model_override: None,
                        provider_override: None,
                        force_capability: Some(IntentCapability::ToolCall),
                        dry_run: false,
                        owner_confirmed: false,
                    }),
                )
            }
            SteerCommand::RerouteBot { bot_slug } => {
                let steps = db.list_agent_steps(run_id).unwrap_or_default();
                let prompt = steps
                    .first()
                    .and_then(|s| serde_json::from_str::<Value>(&s.input_redacted_json).ok())
                    .and_then(|v| v.get("prompt").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                (
                    "running",
                    false,
                    "rerouted_bot",
                    Some(AgentDispatchRequest {
                        bot_slug: bot_slug.clone(),
                        prompt,
                        session_id: run.session_id.clone(),
                        tool_override: None,
                        model_override: None,
                        provider_override: None,
                        force_capability: None,
                        dry_run: false,
                        owner_confirmed: false,
                    }),
                )
            }
            SteerCommand::ApplyOwnerDecision { approved, .. } => {
                if *approved {
                    ("completed", true, "owner_approved", None)
                } else {
                    ("cancelled", true, "owner_rejected", None)
                }
            }
        };
        let _ = db
            .record_agent_recovery_action(
                run_id,
                None,
                cmd.action_name(),
                &params_json,
                actor,
                outcome_label,
            )
            .map_err(|e| e.to_string())?;
        let _ = db
            .update_agent_run(
                run_id,
                AgentRunUpdate {
                    state: Some(next_state),
                    error_code: Some(None),
                    error_text: Some(None),
                    finished,
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())?;
        self.emit(AgentTelemetryEvent {
            event_type: "agent_recovery_applied".to_string(),
            run_id: run_id.to_string(),
            task_id: None,
            step_index: run.active_step_idx,
            step_name: cmd.action_name().to_string(),
            active_tool: run.active_tool.clone(),
            active_subagent: run.active_subagent.clone(),
            elapsed_ms: 0,
            mascot_state: if next_state == "running" {
                "thinking".to_string()
            } else {
                "done".to_string()
            },
            speech: format!("Applied {} ({outcome_label})", cmd.action_name()),
            error_code: None,
            allowed_steer_actions: RecoveryController::allowed_actions_for(next_state),
        });
        if let Some(req) = rerun_req {
            if let Ok(mut decision) = serde_json::from_str::<RouteIntentDecision>(&run.intent_json)
            {
                if let Some(forced) = req.force_capability {
                    decision.capability = forced;
                }
                return self.execute_run(run_id, &req, &decision);
            }
        }
        self.get_run_detail(run_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_jev::IntentCapability;
    use jeo_bot_store::random_hex;
    use std::path::PathBuf;

    struct FakeHost {
        db_path: PathBuf,
        cap: IntentCapability,
        fail_tool: bool,
    }

    impl AgentExecutionHost for FakeHost {
        fn open_db(&self) -> Result<StateDb, String> {
            StateDb::open(&self.db_path).map_err(|e| e.to_string())
        }
        fn route_intent(&self, _prompt: &str, _bot_slug: &str) -> RouteIntentDecision {
            RouteIntentDecision {
                capability: self.cap,
                confidence_bps: 9200,
                tool_candidates: vec!["mock_tool".into()],
                requires_confirm: self.cap == IntentCapability::BrowserCua,
                escalate_to_llm: false,
                budget_ms: 250,
                receipt_sha256: "a".repeat(64),
                fallback_used: false,
                shed: false,
                backend: "stub".into(),
                reason: "stub".into(),
            }
        }
        fn invoke_tool(
            &self,
            _bot_slug: &str,
            target: &str,
            _prompt: &str,
        ) -> Result<ToolDispatchOutcome, String> {
            if self.fail_tool {
                return Err("request timed out".into());
            }
            Ok(ToolDispatchOutcome {
                tool_name: target.into(),
                output_redacted: "ok secret=[REDACTED]".into(),
                latency_ms: 7,
                receipt_sha256: Some("b".repeat(64)),
            })
        }
        fn delegate_team(&self, _bot_slug: &str, _prompt: &str) -> Result<String, String> {
            Ok("team done".into())
        }
        fn synthesize_reply(
            &self,
            _bot_slug: &str,
            _prompt: &str,
            context: &str,
            _model_override: Option<&str>,
            _provider_override: Option<&str>,
            _dry_run: bool,
        ) -> Result<String, String> {
            Ok(format!("synth: {context}"))
        }
    }

    #[test]
    fn agent_layer_handles_todo_schedule_cua_tool_and_steer() {
        let dir = std::env::temp_dir().join(format!("jeo-agent-orch-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        let _ = StateDb::open(&db_path).unwrap();

        let todo_host = Arc::new(FakeHost {
            db_path: db_path.clone(),
            cap: IntentCapability::TodoItem,
            fail_tool: false,
        });
        let layer = AgentOrchestrationLayer::new(todo_host, Arc::new(NoopTelemetryPublisher));
        let req = AgentDispatchRequest {
            bot_slug: "sec".into(),
            prompt: "투두에 추가해줘 보고서 작성".into(),
            session_id: None,
            tool_override: None,
            model_override: None,
            provider_override: None,
            force_capability: None,
            dry_run: true,
            owner_confirmed: false,
        };
        let acc = layer.begin_dispatch(&req).unwrap();
        let det = layer
            .execute_run(&acc.run_id, &req, &acc.initial_intent)
            .unwrap();
        assert_eq!(det.run.state, "completed");
        let db = StateDb::open(&db_path).unwrap();
        let todos = db.list_todo_items(Some("sec"), 10).unwrap();
        assert_eq!(todos.len(), 1);
        assert!(todos[0].title.contains("보고서 작성"));

        let cua_layer = AgentOrchestrationLayer::new(
            Arc::new(FakeHost {
                db_path: db_path.clone(),
                cap: IntentCapability::BrowserCua,
                fail_tool: false,
            }),
            Arc::new(NoopTelemetryPublisher),
        );
        let cua_acc = cua_layer.begin_dispatch(&req).unwrap();
        let cua_det = cua_layer
            .execute_run(&cua_acc.run_id, &req, &cua_acc.initial_intent)
            .unwrap();
        assert_eq!(cua_det.run.state, "blocked");
        assert_eq!(
            cua_det.run.error_code.as_deref(),
            Some("cua_driver_unattached")
        );
        let steered = cua_layer
            .steer_run(&cua_acc.run_id, &SteerCommand::SkipStep, "owner")
            .unwrap();
        assert_eq!(steered.run.state, "completed");
        assert_eq!(steered.recovery_actions.len(), 1);

        let fail_layer = AgentOrchestrationLayer::new(
            Arc::new(FakeHost {
                db_path: db_path.clone(),
                cap: IntentCapability::ToolCall,
                fail_tool: true,
            }),
            Arc::new(NoopTelemetryPublisher),
        );
        let fail_acc = fail_layer.begin_dispatch(&req).unwrap();
        let fail_det = fail_layer
            .execute_run(&fail_acc.run_id, &req, &fail_acc.initial_intent)
            .unwrap();
        assert_eq!(fail_det.run.state, "failed");
        assert_eq!(fail_det.run.error_code.as_deref(), Some("timeout"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
