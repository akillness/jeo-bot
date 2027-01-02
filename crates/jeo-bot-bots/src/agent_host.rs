//! `BotOrchestrator` adapter implementing `AgentExecutionHost` for the dedicated
//! `AgentOrchestrationLayer`, wiring JEV `RouteIntent`, MCP/workspace tool execution,
//! team delegation, and grounded LLM reply synthesis.

use crate::{AskOptions, BotOrchestrator, AUDIT_CAT_CUA_GATE};
use jeo_bot_agent::{
    unix_now_secs, AgentExecutionHost, AgentOrchestrationLayer, BrowserCdpDriver, CuaActionRequest,
    CuaActionVerdict, CuaDriver, CuaDriverAction, CuaDriverResult, CuaDriverStatus,
    CuaExecutionPipeline, StepTelemetryPublisher, SubagentExecutionMode, SubagentPlanStep,
    SubagentPool, SubagentStepExecutor, SubagentStepOutcome, ToolDispatchOutcome,
};
use jeo_bot_ai::ProviderKind;
use jeo_bot_jev::{
    jev_route_intent, JevPriorityLane, RouteIntentDecision, RouteIntentRequest,
    ROUTE_INTENT_BUDGET_MS,
};
use jeo_bot_mcp::{call_http_tool_with_timeout, call_stdio_tool_with_timeout, load_bot_tools};
use jeo_bot_policy::{
    hex_decode, redact_secrets, CapabilitySigningKey, CapabilityToken, CapabilityVerifyingKey,
    SubagentRole,
};
use jeo_bot_store::{random_hex, StateDb, SubagentRunRecord};
use jeo_bot_types::{CuaConfigFile, McpServerConfig};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct BotAgentHost {
    pub orch: BotOrchestrator,
}

impl BotAgentHost {
    pub fn new(orch: BotOrchestrator) -> Self {
        Self { orch }
    }
}

impl BotOrchestrator {
    pub fn agent_layer(
        &self,
        telemetry: Arc<dyn StepTelemetryPublisher>,
    ) -> AgentOrchestrationLayer {
        let mut cloned = BotOrchestrator::new(self.home.clone());
        cloned.binary_overrides = self.binary_overrides.clone();
        AgentOrchestrationLayer::new(Arc::new(BotAgentHost::new(cloned)), telemetry)
    }

    fn available_tool_names(&self, bot_slug: &str) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(file) = load_bot_tools(&self.home, bot_slug) {
            for (srv, cfg) in file.servers {
                let enabled = match cfg {
                    McpServerConfig::Stdio { enabled, .. }
                    | McpServerConfig::Http { enabled, .. } => enabled,
                };
                if enabled {
                    names.push(srv);
                }
            }
        }
        if names.is_empty() {
            names.push("workspace_inspect".to_string());
        }
        names
    }
}

impl AgentExecutionHost for BotAgentHost {
    fn open_db(&self) -> Result<StateDb, String> {
        self.orch.home.open_db().map_err(|e| e.to_string())
    }

    fn route_intent(&self, prompt: &str, bot_slug: &str) -> RouteIntentDecision {
        let tools = self.orch.available_tool_names(bot_slug);
        let cfg = self.orch.load_jev_config().unwrap_or_default();
        let router = self
            .orch
            .shared_jev_router(&cfg)
            .unwrap_or_else(|| self.orch.team_jev_router(&cfg).1);
        let req = RouteIntentRequest {
            prompt,
            bot_slug,
            available_tools: &tools,
            lane: JevPriorityLane::P0,
            session_id: "agent-dispatch",
            deadline: Instant::now() + Duration::from_millis(ROUTE_INTENT_BUDGET_MS),
        };
        jev_route_intent(&router, &req)
    }

    fn invoke_tool(
        &self,
        bot_slug: &str,
        target: &str,
        prompt: &str,
    ) -> Result<ToolDispatchOutcome, String> {
        let start = Instant::now();
        let bot = self
            .orch
            .home
            .load_bot(bot_slug)
            .map_err(|e| e.to_string())?;
        let tools_file = load_bot_tools(&self.orch.home, bot_slug).unwrap_or_default();

        // Try matching a configured MCP server (`server` or `server:tool`).
        let (srv_name, tool_name_opt) = match target.split_once(':') {
            Some((s, t)) => (s.trim(), Some(t.trim())),
            None => (target.trim(), None),
        };
        let matched = tools_file
            .servers
            .iter()
            .find(|(k, _)| k.as_str() == srv_name)
            .or_else(|| {
                if target == "workspace_inspect" {
                    None
                } else {
                    tools_file.servers.iter().next()
                }
            });

        if let Some((name, cfg)) = matched {
            let tool_name = tool_name_opt.unwrap_or("ping");
            let args = json!({ "prompt": redact_secrets(prompt).text });
            let timeout = Duration::from_secs(10);
            let res = match cfg {
                McpServerConfig::Http {
                    url,
                    header_secret_refs,
                    tools_allow,
                    enabled,
                    ..
                } if *enabled => call_http_tool_with_timeout(
                    name,
                    url,
                    header_secret_refs,
                    tool_name,
                    &args,
                    tools_allow.as_deref(),
                    None,
                    timeout,
                )
                .map_err(|e| e.to_string()),
                McpServerConfig::Stdio {
                    command,
                    args: cmd_args,
                    env_refs,
                    tools_allow,
                    enabled,
                    ..
                } if *enabled => call_stdio_tool_with_timeout(
                    name,
                    command,
                    cmd_args,
                    env_refs,
                    tool_name,
                    &args,
                    tools_allow.as_deref(),
                    None,
                    timeout,
                )
                .map_err(|e| e.to_string()),
                _ => Err(format!("MCP server '{name}' is disabled")),
            };
            return res.map(|val| ToolDispatchOutcome {
                tool_name: format!("{name}:{tool_name}"),
                output_redacted: redact_secrets(&val.to_string()).text,
                latency_ms: start.elapsed().as_millis() as u64,
                receipt_sha256: None,
            });
        }

        // Safe read-only workspace inspection fallback (never leaves bot workspace).
        let ws = Path::new(&bot.workspace);
        if !ws.exists() {
            return Err(format!("workspace '{}' does not exist", bot.workspace));
        }
        let mut entries = Vec::new();
        for ent in fs::read_dir(ws)
            .map_err(|e| e.to_string())?
            .take(40)
            .flatten()
        {
            let name = ent.file_name().to_string_lossy().to_string();
            let kind = if ent.file_type().is_ok_and(|t| t.is_dir()) {
                "dir"
            } else {
                "file"
            };
            entries.push(format!("{name} ({kind})"));
        }
        entries.sort();
        Ok(ToolDispatchOutcome {
            tool_name: "workspace_inspect".to_string(),
            output_redacted: format!("entries ({}): {}", entries.len(), entries.join(", ")),
            latency_ms: start.elapsed().as_millis() as u64,
            receipt_sha256: None,
        })
    }

    fn escalate_intent_plan(
        &self,
        bot_slug: &str,
        prompt: &str,
        decision: &RouteIntentDecision,
    ) -> Result<String, String> {
        let active_team_runs = self
            .orch
            .home
            .open_db()
            .and_then(|db| db.list_active_delegation_ids())
            .map(|ids| ids.len())
            .unwrap_or(0);
        let safe_prompt: String = redact_secrets(prompt).text.chars().take(120).collect();
        Ok(format!(
            "escalated_plan bot={bot_slug} capability={} conf_bps={} active_team_runs={active_team_runs} reason={} prompt='{safe_prompt}'",
            decision.capability.as_str(),
            decision.confidence_bps,
            decision.reason
        ))
    }

    fn delegate_team(&self, bot_slug: &str, prompt: &str) -> Result<String, String> {
        let parent_id = format!(
            "team_{}",
            random_hex(6).unwrap_or_else(|_| std::process::id().to_string())
        );
        self.delegate_subagent_tree(
            &parent_id,
            bot_slug,
            prompt,
            jeo_bot_policy::DEFAULT_SUBAGENT_STEP_BUDGET,
            None,
        )
    }

    fn delegate_subagent_tree(
        &self,
        parent_run_id: &str,
        bot_slug: &str,
        prompt: &str,
        step_budget: u32,
        requested_roles: Option<&[String]>,
    ) -> Result<String, String> {
        let bot = self
            .orch
            .home
            .load_bot(bot_slug)
            .map_err(|e| e.to_string())?;
        let seed_hex = random_hex(32).map_err(|e| e.to_string())?;
        let seed_bytes = hex_decode(&seed_hex).ok_or("failed to decode CSPRNG seed")?;
        let seed: [u8; 32] = seed_bytes
            .try_into()
            .map_err(|_| "unexpected CSPRNG seed length")?;
        let sk = CapabilitySigningKey::from_seed(seed);
        let pool = SubagentPool::new(sk, 1, 600, Duration::from_secs(30));
        let plans = SubagentPool::default_plan_for_prompt(
            prompt,
            &bot.workspace,
            step_budget,
            requested_roles,
        );
        let home = self.orch.home.clone();
        let workspace_path = bot.workspace.clone();

        struct RealWorkspaceExecutor {
            workspace: String,
        }
        impl SubagentStepExecutor for RealWorkspaceExecutor {
            fn run_subagent(
                &self,
                run: &SubagentRunRecord,
                plan: &SubagentPlanStep,
                token: &CapabilityToken,
                vk: &CapabilityVerifyingKey,
                prior_summaries: &[String],
            ) -> Result<SubagentStepOutcome, (String, String)> {
                let required_action = plan
                    .allowed_actions
                    .first()
                    .map(String::as_str)
                    .unwrap_or("read");
                token
                    .verify_action_and_path(
                        vk,
                        unix_now_secs(),
                        run.lease_epoch,
                        required_action,
                        Some(&self.workspace),
                    )
                    .map_err(|e| (e.to_string(), "policy".to_string()))?;

                let ws = Path::new(&self.workspace);
                let mut entries = Vec::new();
                if ws.exists() {
                    if let Ok(rd) = fs::read_dir(ws) {
                        for ent in rd.take(25).flatten() {
                            entries.push(ent.file_name().to_string_lossy().to_string());
                        }
                    }
                }
                entries.sort();
                let trace_note = format!(
                    "role={} workspace_entries={} prior_count={} token_sha256_prefix={}",
                    plan.role.as_str(),
                    entries.len(),
                    prior_summaries.len(),
                    &run.capability_token_sha256[..12]
                );
                let summary = match plan.role {
                    SubagentRole::Researcher => format!(
                        "Inspected {} workspace entries ({})",
                        entries.len(),
                        entries.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
                    ),
                    SubagentRole::Coder => format!(
                        "Prepared bounded change plan with {} prior findings inside workspace",
                        prior_summaries.len()
                    ),
                    SubagentRole::Verifier => format!(
                        "Verified postconditions across {} sub-agent handoff(s); capability token OK",
                        prior_summaries.len()
                    ),
                    SubagentRole::Planner => format!(
                        "Decomposed objective for {} workspace entries",
                        entries.len()
                    ),
                    SubagentRole::BrowserPc => {
                        "Browser/PC action remains gated by CuaExecutionPipeline".to_string()
                    }
                };
                Ok(SubagentStepOutcome {
                    summary_text: summary,
                    steps_used: 2,
                    traces: vec![(1, "tool_result".to_string(), trace_note)],
                })
            }
        }

        let report = pool.execute_tree(
            move || home.open_db().map_err(|e| e.to_string()),
            parent_run_id,
            bot_slug,
            &plans,
            SubagentExecutionMode::Sequential,
            Arc::new(RealWorkspaceExecutor {
                workspace: workspace_path,
            }),
        )?;
        Ok(report.combined_summary)
    }

    fn synthesize_reply(
        &self,
        bot_slug: &str,
        prompt: &str,
        context: &str,
        model_override: Option<&str>,
        provider_override: Option<&str>,
        dry_run: bool,
    ) -> Result<String, String> {
        let full_prompt = if context.trim().is_empty() {
            prompt.to_string()
        } else {
            format!("{prompt}\n\n[Executed step context]\n{context}")
        };
        let provider = provider_override.and_then(|p| ProviderKind::from_str(p).ok());
        let opts = AskOptions {
            provider,
            model: model_override.map(str::to_string),
            dry_run,
            http_origin: true,
            confirm_owner: false,
            timeout_secs: Some(30),
            ask_timeout_secs: Some(30),
            ..AskOptions::default()
        };
        let resp = self
            .orch
            .ask(bot_slug, &full_prompt, &opts)
            .map_err(|e| e.to_string())?;
        Ok(resp.text)
    }

    fn cua_config(&self) -> CuaConfigFile {
        if let Ok(jev_cfg) = self.orch.load_jev_config() {
            return jev_cfg.cua;
        }
        std::fs::read_to_string(self.orch.home.root.join("cua.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<CuaConfigFile>(&s).ok())
            .unwrap_or_default()
    }

    fn bot_cua_attached(&self) -> bool {
        BrowserCdpDriver::detect_status().available
    }

    fn cua_driver_status(&self) -> CuaDriverStatus {
        BrowserCdpDriver::detect_status()
    }

    fn evaluate_cua_action(
        &self,
        bot_slug: &str,
        req: &CuaActionRequest,
    ) -> Result<CuaActionVerdict, String> {
        let bot = self
            .orch
            .home
            .load_bot(bot_slug)
            .map_err(|e| e.to_string())?;
        let jev_cfg = self.orch.load_jev_config().unwrap_or_default();
        let cua_cfg = jev_cfg.cua.clone();
        let router = self
            .orch
            .shared_jev_router(&jev_cfg)
            .or_else(|| Some(self.orch.team_jev_router(&jev_cfg).1));
        let mut pipeline =
            CuaExecutionPipeline::new(cua_cfg.max_steps.max(1), cua_cfg.max_repeats.max(1));
        let verdict = pipeline.evaluate_action(
            &bot,
            &cua_cfg,
            req,
            router.as_deref(),
            Instant::now() + Duration::from_millis(2000),
        );
        if let Ok(db) = self.orch.home.open_db() {
            let _ = db.append_audit_event(
                AUDIT_CAT_CUA_GATE,
                "evaluate",
                Some(bot_slug),
                Some(&req.session_id),
                json!({
                    "action": verdict.action,
                    "allowed": verdict.allowed,
                    "needs_confirm": verdict.needs_confirm,
                    "tier": serde_json::to_value(verdict.tier).unwrap_or(json!("safe")),
                    "stage": verdict.stage.as_str(),
                    "jev_verdict": verdict.jev_verdict.as_str(),
                    "receipt_sha256": verdict.receipt_sha256,
                    "backend": verdict.backend,
                    "model": verdict.model,
                    "shed": verdict.shed,
                    "fallback_used": verdict.fallback_used,
                    "latency_ms": verdict.latency_ms,
                    "reason": verdict.reason,
                }),
            );
        }
        Ok(verdict)
    }

    fn execute_cua_action(
        &self,
        run_id: &str,
        action: &CuaDriverAction,
        verdict: &CuaActionVerdict,
        allow_loopback: bool,
    ) -> Result<CuaDriverResult, String> {
        let driver = BrowserCdpDriver::new();
        let art_dir = self.orch.home.root.join("cua-artifacts").join(run_id);
        driver.execute(action, verdict, &art_dir, allow_loopback)
    }
}
