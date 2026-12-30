//! OpenAI & Anthropic compatible proxy routes served by `jbs serve`.
//!
//! Security contract:
//! - Incoming proxy bearer/`x-api-key` token is verified before entering this module
//!   and is NEVER passed into this module or forwarded upstream.
//! - Body cap (`MAX_PROXY_REQUEST_BODY_BYTES = 1 MiB`), message cap (`MAX_PROXY_MESSAGES = 128`),
//!   `Origin` block, `Transfer-Encoding` rejection, and isolated proxy rate limits are enforced.
//! - All error messages are passed through `env_filter::redact_secrets`.

use crate::RuntimeIngressConfig;
use jeo_bot_ai::{
    default_route_for_provider, resolve_router_timeout_secs, AiError, ChatMessage, ChatRequest,
    ChatResponse, RunControl, SmartRouterProvider,
};
use jeo_bot_bots::{
    assemble_secretary_prompt_with_kg_and_blocked_skills, estimate_tokens, BotOrchestrator,
    BotsError, PromptAssemblyContext,
};
use jeo_bot_policy::{
    redact_secrets, validate_bot_slug, validate_router_model_name, validate_router_provider_name,
    MAX_PROXY_MESSAGES,
};
use jeo_bot_store::{random_hex, BotHome};
use jeo_bot_types::{
    CostTier, ProviderRouteEntry, RequestOrigin, RouterConfig, RouterProfile, ThinkingLevel,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::str::FromStr;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProxyTarget {
    Router(RouterProfile),
    Bot(String),
    Explicit { provider: String, model: String },
}

pub(crate) fn proxy_error_payload(path: &str, err_type: &str, code: &str, message: &str) -> Value {
    if path == "/v1/messages" {
        json!({
            "type": "error",
            "error": {
                "type": err_type,
                "message": message,
            }
        })
    } else {
        json!({
            "error": {
                "message": message,
                "type": err_type,
                "code": code,
            }
        })
    }
}

struct ProxyInputError {
    code: &'static str,
    message: String,
}

impl ProxyInputError {
    fn invalid(msg: impl Into<String>) -> Self {
        Self {
            code: "invalid_request",
            message: msg.into(),
        }
    }

    fn unsupported(msg: impl Into<String>) -> Self {
        Self {
            code: "unsupported_feature",
            message: msg.into(),
        }
    }
}

pub(crate) fn handle_proxy_request(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    method: &str,
    path: &str,
    body: &[u8],
    stream: &TcpStream,
    proxy_guard: Option<crate::ActiveConnGuard>,
) -> Result<(), std::io::Error> {
    match (method, path) {
        ("POST", "/v1/chat/completions") => {
            handle_openai_chat(home, runtime, body, stream, proxy_guard)
        }
        ("POST", "/v1/messages") => {
            handle_anthropic_messages(home, runtime, body, stream, proxy_guard)
        }
        ("GET", "/v1/models") => handle_models(home, runtime, stream),
        ("GET", "/v1/router/status") => handle_router_status(home, runtime, stream),
        _ => write_proxy_json(
            stream,
            404,
            "Not Found",
            &proxy_error_payload(path, "invalid_request_error", "not_found", "not_found"),
            &[],
        ),
    }
}

fn load_router_config_for_runtime(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
) -> Option<RouterConfig> {
    #[cfg(test)]
    if runtime.router_test_loopback {
        let raw = std::fs::read_to_string(home.router_config_path()).ok()?;
        return serde_json::from_str(&raw).ok();
    }
    let _ = runtime;
    home.load_router_config().ok().flatten()
}

fn build_router(home: &BotHome, runtime: &RuntimeIngressConfig) -> SmartRouterProvider {
    let router = SmartRouterProvider::new(home.clone());
    #[cfg(test)]
    let router = {
        let mut r = router.with_test_loopback(runtime.router_test_loopback);
        if let Some(ref env) = runtime.router_test_env {
            r = r.with_test_env(env.clone());
        }
        if let Some((cc, ol)) = runtime.router_test_probes {
            r = r.with_test_probes(cc, ol);
        }
        r
    };
    #[cfg(not(test))]
    let _ = runtime;
    router
}

fn parse_proxy_model_target(
    raw_model: &str,
    router_cfg: Option<&RouterConfig>,
) -> Result<ProxyTarget, String> {
    let model = raw_model.trim();
    if model.is_empty() {
        return Err("missing 'model' field".to_string());
    }
    if model == "router" || model == "router:default" {
        return Ok(ProxyTarget::Router(RouterProfile::Default));
    }
    if let Some(profile_s) = model.strip_prefix("router:") {
        let profile = RouterProfile::from_str(profile_s)?;
        return Ok(ProxyTarget::Router(profile));
    }
    if let Some(slug) = model.strip_prefix("bot:") {
        validate_bot_slug(slug).map_err(|e| e.to_string())?;
        return Ok(ProxyTarget::Bot(slug.to_string()));
    }
    if let Some((prov_raw, model_part)) = model.split_once('/') {
        let prov = validate_router_provider_name(prov_raw).map_err(|e| e.to_string())?;
        validate_router_model_name(model_part).map_err(|e| e.to_string())?;
        return Ok(ProxyTarget::Explicit {
            provider: prov,
            model: model_part.to_string(),
        });
    }
    if let Some(cfg) = router_cfg {
        if let Some(found) = cfg.routes.iter().find(|r| r.enabled && r.model == model) {
            return Ok(ProxyTarget::Explicit {
                provider: found.provider.clone(),
                model: found.model.clone(),
            });
        }
    }
    Err(format!(
        "unsupported model '{model}' (expected 'router', 'router:<profile>', 'bot:<slug>', or '<provider>/<model>')"
    ))
}

fn reject_unsupported_tool_fields(parsed: &Value) -> Result<(), ProxyInputError> {
    for key in ["tools", "functions"] {
        if let Some(val) = parsed.get(key) {
            if !val.is_null() && val.as_array().is_none_or(|a| !a.is_empty()) {
                return Err(ProxyInputError::unsupported(format!(
                    "unsupported_feature: '{key}' is not supported by this text-only proxy"
                )));
            }
        }
    }
    for key in ["tool_choice", "function_call"] {
        if let Some(val) = parsed.get(key) {
            if !val.is_null() && val.as_str() != Some("none") {
                return Err(ProxyInputError::unsupported(format!(
                    "unsupported_feature: '{key}' is not supported by this text-only proxy"
                )));
            }
        }
    }
    Ok(())
}

fn sanitize_block_type_label(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(24)
        .collect();
    if cleaned.is_empty() {
        "non-text".to_string()
    } else {
        cleaned
    }
}

fn extract_content_text(value: &Value) -> Result<String, ProxyInputError> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Array(blocks) => {
            let mut parts = Vec::with_capacity(blocks.len());
            for block in blocks {
                let Some(obj) = block.as_object() else {
                    return Err(ProxyInputError::unsupported(
                        "unsupported_feature: only text content blocks are supported by this text-only proxy",
                    ));
                };
                let btype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if btype != "text" {
                    let label = sanitize_block_type_label(btype);
                    return Err(ProxyInputError::unsupported(format!(
                        "unsupported_feature: content block type '{label}' is not supported by this text-only proxy"
                    )));
                }
                let Some(text) = obj.get("text").and_then(Value::as_str) else {
                    return Err(ProxyInputError::invalid(
                        "text content block must include a string 'text' field",
                    ));
                };
                parts.push(text.to_string());
            }
            Ok(parts.join("\n"))
        }
        _ => Err(ProxyInputError::invalid(
            "message content must be a string or array of text blocks",
        )),
    }
}

fn parse_messages_array(
    raw: Option<&Value>,
    allow_developer_role: bool,
) -> Result<(Vec<String>, Vec<ChatMessage>), ProxyInputError> {
    let Some(arr) = raw.and_then(Value::as_array) else {
        return Err(ProxyInputError::invalid("missing 'messages' array"));
    };
    if arr.is_empty() {
        return Err(ProxyInputError::invalid("'messages' must not be empty"));
    }
    if arr.len() > MAX_PROXY_MESSAGES as usize {
        return Err(ProxyInputError::invalid(format!(
            "'messages' exceeds limit of {MAX_PROXY_MESSAGES} entries"
        )));
    }
    let mut system_parts = Vec::new();
    let mut chat_msgs = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(role_raw) = item.get("role").and_then(Value::as_str) else {
            return Err(ProxyInputError::invalid(
                "each message must have a string 'role'",
            ));
        };
        let role = role_raw.trim().to_ascii_lowercase();
        if matches!(role.as_str(), "tool" | "function") {
            return Err(ProxyInputError::unsupported(
                "unsupported_feature: tool/function message roles are not supported by this text-only proxy",
            ));
        }
        let is_system_role = role == "system" || (allow_developer_role && role == "developer");
        if !is_system_role && !matches!(role.as_str(), "user" | "assistant") {
            return Err(ProxyInputError::invalid(format!(
                "unsupported message role '{role}'"
            )));
        }
        if let Some(tc) = item.get("tool_calls") {
            if !tc.is_null() && tc.as_array().is_none_or(|a| !a.is_empty()) {
                return Err(ProxyInputError::unsupported(
                    "unsupported_feature: 'tool_calls' is not supported by this text-only proxy",
                ));
            }
        }
        if let Some(fc) = item.get("function_call") {
            if !fc.is_null() {
                return Err(ProxyInputError::unsupported(
                    "unsupported_feature: 'function_call' is not supported by this text-only proxy",
                ));
            }
        }
        let content_val = item
            .get("content")
            .ok_or_else(|| ProxyInputError::invalid("each message must have 'content'"))?;
        let text = extract_content_text(content_val)?;
        if is_system_role {
            if !text.trim().is_empty() {
                system_parts.push(text);
            }
        } else {
            chat_msgs.push(ChatMessage {
                role,
                content: text,
            });
        }
    }
    if chat_msgs.is_empty() {
        return Err(ProxyInputError::invalid(
            "'messages' must contain at least one user or assistant message",
        ));
    }
    Ok((system_parts, chat_msgs))
}

fn parse_optional_max_tokens(raw: Option<&Value>) -> Result<Option<u32>, String> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let n = val
        .as_u64()
        .ok_or_else(|| "'max_tokens' must be a positive integer".to_string())?;
    if n == 0 || n > 65_536 {
        return Err("'max_tokens' must be in range 1..=65536".to_string());
    }
    Ok(Some(n as u32))
}

fn parse_optional_temperature(raw: Option<&Value>) -> Result<Option<f64>, String> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let t = val
        .as_f64()
        .ok_or_else(|| "'temperature' must be a finite number in 0.0..=2.0".to_string())?;
    if !t.is_finite() || !(0.0..=2.0).contains(&t) {
        return Err("'temperature' must be a finite number in 0.0..=2.0".to_string());
    }
    Ok(Some(t))
}

fn parse_optional_thinking(raw: Option<&Value>) -> Result<Option<ThinkingLevel>, String> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let s = val
        .as_str()
        .ok_or_else(|| "'reasoning_effort' must be a string".to_string())?;
    match s.trim().to_ascii_lowercase().as_str() {
        "none" => Ok(Some(ThinkingLevel::Off)),
        "minimal" => Ok(Some(ThinkingLevel::Low)),
        "xhigh" => Ok(Some(ThinkingLevel::Max)),
        _ => ThinkingLevel::from_str(s).map(Some),
    }
}

fn parse_anthropic_thinking(parsed: &Value) -> Result<Option<ThinkingLevel>, String> {
    let output_effort = parsed.get("output_config").and_then(|o| o.get("effort"));
    match parsed.get("thinking") {
        None | Some(Value::Null) => parse_optional_thinking(output_effort),
        Some(obj) => {
            let kind = obj
                .get("type")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase());
            match kind.as_deref() {
                Some("disabled") => Ok(Some(ThinkingLevel::Off)),
                Some("adaptive") | Some("between_tools") => {
                    match parse_optional_thinking(output_effort)? {
                        Some(lvl) => Ok(Some(lvl)),
                        None => Ok(Some(ThinkingLevel::Medium)),
                    }
                }
                Some("enabled") => {
                    let budget = obj.get("budget_tokens").and_then(Value::as_u64);
                    let lvl = match budget {
                        Some(b) if b <= 2048 => ThinkingLevel::Low,
                        Some(b) if b <= 6144 => ThinkingLevel::Medium,
                        Some(b) if b <= 16384 => ThinkingLevel::High,
                        Some(_) => ThinkingLevel::Max,
                        None => ThinkingLevel::Medium,
                    };
                    Ok(Some(lvl))
                }
                _ => Err(
                    "invalid 'thinking.type' (expected: enabled, adaptive, between_tools, disabled)"
                        .into(),
                ),
            }
        }
    }
}

fn estimate_prompt_tokens(system_prompt: &str, messages: &[ChatMessage]) -> usize {
    let mut total = estimate_tokens(system_prompt);
    for m in messages {
        total = total.saturating_add(estimate_tokens(&m.content));
    }
    total
}

struct ProxyExecutionInput<'a> {
    target: &'a ProxyTarget,
    router_cfg: Option<&'a RouterConfig>,
    system_prompt: String,
    messages: Vec<ChatMessage>,
    max_tokens: Option<u32>,
    temperature: Option<f64>,
    thinking: Option<ThinkingLevel>,
}

struct ProxyExecutionOutput {
    resp: ChatResponse,
    provider: String,
    model: String,
    fallbacks: usize,
}

const PROXY_SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);

type ProxyExecError = (u16, &'static str, &'static str, &'static str, String);
type ProxyExecResult = Result<ProxyExecutionOutput, ProxyExecError>;

/// A client can only wait or try again after most failures. Without an AI that can answer, the
/// owner has to act first, so that has its own code, the same as for the channel webhooks.
pub(crate) fn owner_must_act(e: &AiError) -> Option<&'static str> {
    match e {
        AiError::NoProviderConfigured(_) => Some("no_provider_configured"),
        AiError::NotRouted(_) => Some("provider_not_routed"),
        _ => None,
    }
}

fn ai_failed(orch: &BotOrchestrator, e: AiError) -> ProxyExecError {
    let e = orch.explain_no_ai(e, RequestOrigin::ApiToken, None);
    let text = redact_secrets(&e.to_string()).text;
    match owner_must_act(&e) {
        Some(code) => (503, "Service Unavailable", "api_error", code, text),
        None => (502, "Bad Gateway", "api_error", "upstream_error", text),
    }
}

fn wait_for_proxy_worker_with_keepalive(
    stream: &TcpStream,
    rx: &std::sync::mpsc::Receiver<ProxyExecResult>,
) -> Option<ProxyExecResult> {
    let mut s = stream;
    loop {
        match rx.recv_timeout(PROXY_SSE_KEEPALIVE_INTERVAL) {
            Ok(res) => return Some(res),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if s.write_all(b": keepalive\n\n").is_err() || s.flush().is_err() {
                    return None;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Some(Err((
                    500,
                    "Internal Server Error",
                    "api_error",
                    "internal_error",
                    "proxy worker terminated unexpectedly".to_string(),
                )));
            }
        }
    }
}

fn execute_proxy_target(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    input: ProxyExecutionInput<'_>,
) -> Result<ProxyExecutionOutput, (u16, &'static str, &'static str, &'static str, String)> {
    let ProxyExecutionInput {
        target,
        router_cfg,
        system_prompt,
        messages,
        max_tokens,
        temperature,
        thinking,
    } = input;
    let last_user_prompt = messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .or_else(|| messages.last())
        .map(|m| m.content.clone())
        .unwrap_or_default();

    let orch = runtime.orchestrator(home);
    let ai_failed = |e| ai_failed(&orch, e);
    let _turn_guard = orch.enter_interactive_turn_guard();
    let mut router = build_router(home, runtime);
    let jev_cfg_opt = orch.load_jev_config().ok();
    let attached_jev = jev_cfg_opt.as_ref().and_then(|cfg| {
        match cfg.mode_for_op(jeo_bot_types::JevOperation::RouteModel) {
            jeo_bot_types::JevRuntimeMode::Advisory | jeo_bot_types::JevRuntimeMode::Enforce => {
                orch.shared_jev_router(cfg)
            }
            jeo_bot_types::JevRuntimeMode::Off | jeo_bot_types::JevRuntimeMode::Shadow => None,
        }
    });
    if let Some(ref jev) = attached_jev {
        router = router.with_jev_router(std::sync::Arc::clone(jev));
    }
    let resp = match target {
        ProxyTarget::Router(profile) => {
            let req = ChatRequest {
                bot_slug: "proxy".to_string(),
                system_prompt,
                user_prompt: last_user_prompt,
                model: None,
                provider: Some(jeo_bot_ai::ProviderKind::Router),
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: None,
                workspace: None,
                timeout_secs: None,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(*profile),
                thinking,
                agent_role: None,
                orca_account: None,
                require_agent_login_even_in_dry_run: false,
                progress_tx: None,
                origin: RequestOrigin::ApiToken,
                control: RunControl::new(runtime.work_token(), None),
                ..ChatRequest::default()
            };
            let res = router.complete(&req);
            if let Some(ref jev) = attached_jev {
                orch.record_router_snapshot(jev);
            }
            if let Some(ref advice) = router.take_last_jev_route_advice() {
                orch.record_jev_route_advice_audit(Some("proxy"), advice);
            }
            let (r, _decision) = res.map_err(ai_failed)?;
            r
        }
        ProxyTarget::Bot(slug) => {
            let bot = home.load_bot(slug).map_err(|e| {
                (
                    404,
                    "Not Found",
                    "invalid_request_error",
                    "bot_not_found",
                    redact_secrets(&e.to_string()).text,
                )
            })?;
            if bot.paused {
                return Err((
                    409,
                    "Conflict",
                    "invalid_request_error",
                    "bot_paused",
                    format!("bot '{slug}' is paused"),
                ));
            }
            let recall_hits = home
                .open_db()
                .ok()
                .and_then(|db| {
                    db.search_memories_recall(&last_user_prompt, &bot.slug, 6)
                        .ok()
                })
                .unwrap_or_default();
            let blocked_skills = orch.blocked_skills_for_prompt(&bot.slug).map_err(|e| {
                (
                    503,
                    "Service Unavailable",
                    "api_error",
                    "skill_registry_unavailable",
                    redact_secrets(&e.to_string()).text,
                )
            })?;
            let assembled = assemble_secretary_prompt_with_kg_and_blocked_skills(
                home,
                &bot,
                PromptAssemblyContext {
                    user_prompt: &last_user_prompt,
                    extra_skills_dirs: &[],
                    recall_hits: &recall_hits,
                    room_context: None,
                    room_total_messages: None,
                },
                None,
                Some(&blocked_skills),
            )
            .map_err(|e| {
                (
                    500,
                    "Internal Server Error",
                    "api_error",
                    "internal_error",
                    redact_secrets(&e.to_string()).text,
                )
            })?;
            let combined_sys = if system_prompt.trim().is_empty() {
                assembled.system_prompt
            } else {
                format!("{}\n\n{system_prompt}", assembled.system_prompt)
            };
            let bot_provider = bot
                .provider
                .as_deref()
                .and_then(|p| jeo_bot_ai::ProviderKind::from_str(p).ok());
            let has_enabled_routes = router_cfg.is_some_and(|c| c.routes.iter().any(|r| r.enabled));
            let use_router = bot_provider == Some(jeo_bot_ai::ProviderKind::Router)
                || (bot_provider.is_none() && bot.model.is_none() && has_enabled_routes);
            let timeout = resolve_router_timeout_secs(
                router_cfg.and_then(|c| c.default_timeout_secs),
                std::env::var("JEO_BOT_ROUTER_TIMEOUT_SECS").ok().as_deref(),
                None,
            );
            let resolved_profile_dir = if !use_router {
                match bot_provider.and_then(jeo_bot_ai::ProviderKind::cli_agent) {
                    Some(kind) => orch
                        .resolve_managed_account_profile(
                            kind,
                            None,
                            bot.managed_account.as_deref(),
                            None,
                        )
                        .map(|(_, p)| p)
                        .map_err(|e| {
                            (
                                502,
                                "Bad Gateway",
                                "api_error",
                                "upstream_error",
                                redact_secrets(&e.to_string()).text,
                            )
                        })?,
                    None => None,
                }
            } else {
                None
            };
            let req = ChatRequest {
                bot_slug: bot.slug.clone(),
                system_prompt: combined_sys,
                user_prompt: last_user_prompt,
                model: if use_router { None } else { bot.model.clone() },
                provider: bot_provider,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: resolved_profile_dir,
                workspace: Some(bot.workspace.clone()),
                timeout_secs: Some(timeout),
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: if use_router {
                    None
                } else {
                    Some(RouterProfile::Default)
                },
                thinking: thinking
                    .or(bot.thinking)
                    .or_else(|| router_cfg.map(|c| c.default_thinking)),
                agent_role: bot.role,
                orca_account: bot.orca_account.clone(),
                require_agent_login_even_in_dry_run: false,
                progress_tx: None,
                origin: RequestOrigin::ApiToken,
                access_mode: Some(bot.access_mode),
                control: RunControl::new(runtime.work_token(), None),
            };
            if use_router {
                let res = router.complete(&req);
                if let Some(ref jev) = attached_jev {
                    orch.record_router_snapshot(jev);
                }
                if let Some(ref advice) = router.take_last_jev_route_advice() {
                    orch.record_jev_route_advice_audit(Some(&bot.slug), advice);
                }
                res.map(|(r, _)| r).map_err(ai_failed)?
            } else {
                let ai = jeo_bot_ai::AiRouter::with_timeout(timeout).with_home(home.clone());
                #[cfg(test)]
                let ai = {
                    let mut a = ai.with_test_loopback(runtime.router_test_loopback);
                    if let Some(ref env) = runtime.router_test_env {
                        a = a.with_test_env(env.clone());
                    }
                    a
                };
                let ai = ai.with_agent_bins(orch.binary_overrides().clone());
                // Any AI that is connected may answer, as for `jbs ask`.
                let answer = runtime.orchestrator(home).with_ai(ai).complete_chat(&req);
                answer.map_err(|e| match e {
                    BotsError::Ai(e) => ai_failed(e),
                    e => ai_failed(AiError::Router(e.to_string())),
                })?
            }
        }
        ProxyTarget::Explicit { provider, model } => {
            let route = router_cfg
                .and_then(|cfg| {
                    cfg.routes
                        .iter()
                        .find(|r| r.provider == *provider && r.model == *model)
                        .cloned()
                })
                .unwrap_or_else(|| {
                    let mut base =
                        default_route_for_provider(provider).unwrap_or(ProviderRouteEntry {
                            provider: provider.clone(),
                            model: model.clone(),
                            api_key_env: None,
                            base_url: None,
                            cost_tier: CostTier::Medium,
                            max_context_tokens: 128_000,
                            priority: 100,
                            enabled: true,
                            cooldown_secs: 60,
                            profiles: vec![RouterProfile::Default],
                            agent: None,
                            role: None,
                            orca_account: None,
                            managed_account: None,
                            coding_workspace: None,
                        });
                    base.model = model.clone();
                    base
                });
            let req = ChatRequest {
                bot_slug: "proxy".to_string(),
                system_prompt,
                user_prompt: last_user_prompt,
                model: Some(model.clone()),
                provider: None,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: None,
                workspace: None,
                timeout_secs: None,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(RouterProfile::Default),
                thinking,
                agent_role: None,
                orca_account: None,
                require_agent_login_even_in_dry_run: false,
                progress_tx: None,
                origin: RequestOrigin::ApiToken,
                control: RunControl::new(runtime.work_token(), None),
                ..ChatRequest::default()
            };
            router
                .complete_explicit_route(&route, &req)
                .map_err(|e| match e {
                    AiError::Router(ref msg)
                        if msg.contains("disabled") || msg.contains("cooldown") =>
                    {
                        (
                            503,
                            "Service Unavailable",
                            "overloaded_error",
                            "route_unavailable",
                            redact_secrets(msg).text,
                        )
                    }
                    other => ai_failed(other),
                })?
        }
    };

    let (hdr_provider, hdr_model, hdr_fallbacks) = if let Some(ref trace) = resp.router_trace {
        (
            sanitize_header_value(&trace.selected_provider),
            sanitize_header_value(&trace.selected_model),
            trace.fallback_attempts,
        )
    } else {
        (
            sanitize_header_value(resp.provider.as_str()),
            sanitize_header_value(&resp.model),
            0,
        )
    };
    Ok(ProxyExecutionOutput {
        resp,
        provider: hdr_provider,
        model: hdr_model,
        fallbacks: hdr_fallbacks,
    })
}

fn handle_openai_chat(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    body: &[u8],
    stream: &TcpStream,
    proxy_guard: Option<crate::ActiveConnGuard>,
) -> Result<(), std::io::Error> {
    const PATH: &str = "/v1/chat/completions";
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_json_body",
                    "invalid_json_body",
                ),
                &[],
            );
        }
    };
    if let Err(err) = reject_unsupported_tool_fields(&parsed) {
        return write_proxy_json(
            stream,
            400,
            "Bad Request",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                err.code,
                &redact_secrets(&err.message).text,
            ),
            &[],
        );
    }
    let router_cfg = load_router_config_for_runtime(home, runtime);
    let model_raw = parsed["model"].as_str().unwrap_or("");
    let target = match parse_proxy_model_target(model_raw, router_cfg.as_ref()) {
        Ok(t) => t,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_model",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let (system_parts, messages) = match parse_messages_array(parsed.get("messages"), true) {
        Ok(res) => res,
        Err(err) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    err.code,
                    &redact_secrets(&err.message).text,
                ),
                &[],
            );
        }
    };
    let max_completion_tokens = match parse_optional_max_tokens(parsed.get("max_completion_tokens"))
    {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let max_tokens_raw = match parse_optional_max_tokens(parsed.get("max_tokens")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let max_tokens = max_completion_tokens.or(max_tokens_raw);
    let temperature = match parse_optional_temperature(parsed.get("temperature")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let thinking = match parse_optional_thinking(parsed.get("reasoning_effort")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let want_stream = parsed
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let system_prompt = system_parts.join("\n\n");
    let prompt_tokens = estimate_prompt_tokens(&system_prompt, &messages);

    if want_stream {
        let mut s = stream;
        write_sse_head(s, &[])?;
        let home_bg = home.clone();
        let runtime_bg = runtime.clone();
        let target_bg = target.clone();
        let router_cfg_bg = router_cfg.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _proxy_guard = proxy_guard;
            let res = execute_proxy_target(
                &home_bg,
                &runtime_bg,
                ProxyExecutionInput {
                    target: &target_bg,
                    router_cfg: router_cfg_bg.as_ref(),
                    system_prompt,
                    messages,
                    max_tokens,
                    temperature,
                    thinking,
                },
            );
            let _ = tx.send(res);
        });
        let Some(res) = wait_for_proxy_worker_with_keepalive(stream, &rx) else {
            return Ok(());
        };
        let ProxyExecutionOutput {
            resp,
            provider: hdr_provider,
            model: hdr_model,
            fallbacks: _,
        } = match res {
            Ok(r) => r,
            Err((_status, _reason, err_type, code, msg)) => {
                write_sse_event(s, "error", &proxy_error_payload(PATH, err_type, code, &msg))?;
                s.write_all(b"data: [DONE]\n\n")?;
                s.flush()?;
                let _ = stream.shutdown(Shutdown::Write);
                return Ok(());
            }
        };
        let id = format!(
            "chatcmpl-{}",
            random_hex(6).unwrap_or_else(|_| "000000000000".to_string())
        );
        let created = unix_now_secs();
        let model_out = format!("{hdr_provider}/{hdr_model}");
        let chunk_delta = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model_out,
            "choices": [{
                "index": 0,
                "delta": { "role": "assistant", "content": resp.text },
                "finish_reason": Value::Null,
            }]
        });
        write_sse_data(s, &chunk_delta)?;
        let chunk_done = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model_out,
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": "stop",
            }]
        });
        write_sse_data(s, &chunk_done)?;
        s.write_all(b"data: [DONE]\n\n")?;
        s.flush()?;
        let _ = stream.shutdown(Shutdown::Write);
        return Ok(());
    }

    let ProxyExecutionOutput {
        resp,
        provider: hdr_provider,
        model: hdr_model,
        fallbacks: hdr_fallbacks,
    } = match execute_proxy_target(
        home,
        runtime,
        ProxyExecutionInput {
            target: &target,
            router_cfg: router_cfg.as_ref(),
            system_prompt,
            messages,
            max_tokens,
            temperature,
            thinking,
        },
    ) {
        Ok(r) => r,
        Err((status, reason, err_type, code, msg)) => {
            return write_proxy_json(
                stream,
                status,
                reason,
                &proxy_error_payload(PATH, err_type, code, &msg),
                &[],
            );
        }
    };

    let fb_str = hdr_fallbacks.to_string();
    let jeo_headers = [
        ("X-Jeo-Provider", hdr_provider.as_str()),
        ("X-Jeo-Model", hdr_model.as_str()),
        ("X-Jeo-Fallbacks", fb_str.as_str()),
    ];
    let id = format!(
        "chatcmpl-{}",
        random_hex(6).unwrap_or_else(|_| "000000000000".to_string())
    );
    let created = unix_now_secs();
    let model_out = format!("{hdr_provider}/{hdr_model}");

    let completion_tokens = estimate_tokens(&resp.text);
    let payload = json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model_out,
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": resp.text,
            },
            "finish_reason": "stop",
        }],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens.saturating_add(completion_tokens),
        },
    });
    write_proxy_json(stream, 200, "OK", &payload, &jeo_headers)
}

fn handle_anthropic_messages(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    body: &[u8],
    stream: &TcpStream,
    proxy_guard: Option<crate::ActiveConnGuard>,
) -> Result<(), std::io::Error> {
    const PATH: &str = "/v1/messages";
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_json_body",
                    "invalid_json_body",
                ),
                &[],
            );
        }
    };
    if let Err(err) = reject_unsupported_tool_fields(&parsed) {
        return write_proxy_json(
            stream,
            400,
            "Bad Request",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                err.code,
                &redact_secrets(&err.message).text,
            ),
            &[],
        );
    }
    let router_cfg = load_router_config_for_runtime(home, runtime);
    let model_raw = parsed["model"].as_str().unwrap_or("");
    let target = match parse_proxy_model_target(model_raw, router_cfg.as_ref()) {
        Ok(t) => t,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_model",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let (mut system_parts, messages) = match parse_messages_array(parsed.get("messages"), false) {
        Ok(res) => res,
        Err(err) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    err.code,
                    &redact_secrets(&err.message).text,
                ),
                &[],
            );
        }
    };
    if let Some(sys_val) = parsed.get("system") {
        if !sys_val.is_null() {
            match extract_content_text(sys_val) {
                Ok(sys_text) => {
                    if !sys_text.trim().is_empty() {
                        system_parts.insert(0, sys_text);
                    }
                }
                Err(err) => {
                    return write_proxy_json(
                        stream,
                        400,
                        "Bad Request",
                        &proxy_error_payload(
                            PATH,
                            "invalid_request_error",
                            err.code,
                            &redact_secrets(&err.message).text,
                        ),
                        &[],
                    );
                }
            }
        }
    }
    let max_tokens = match parse_optional_max_tokens(parsed.get("max_tokens")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let temperature = match parse_optional_temperature(parsed.get("temperature")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let thinking = match parse_anthropic_thinking(&parsed) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
                &[],
            );
        }
    };
    let want_stream = parsed
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let system_prompt = system_parts.join("\n\n");
    let input_tokens = estimate_prompt_tokens(&system_prompt, &messages);

    if want_stream {
        let mut s = stream;
        write_sse_head(s, &[])?;
        let home_bg = home.clone();
        let runtime_bg = runtime.clone();
        let target_bg = target.clone();
        let router_cfg_bg = router_cfg.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _proxy_guard = proxy_guard;
            let res = execute_proxy_target(
                &home_bg,
                &runtime_bg,
                ProxyExecutionInput {
                    target: &target_bg,
                    router_cfg: router_cfg_bg.as_ref(),
                    system_prompt,
                    messages,
                    max_tokens,
                    temperature,
                    thinking,
                },
            );
            let _ = tx.send(res);
        });
        let Some(res) = wait_for_proxy_worker_with_keepalive(stream, &rx) else {
            return Ok(());
        };
        let ProxyExecutionOutput {
            resp,
            provider: hdr_provider,
            model: hdr_model,
            fallbacks: _,
        } = match res {
            Ok(r) => r,
            Err((_status, _reason, err_type, code, msg)) => {
                write_sse_event(s, "error", &proxy_error_payload(PATH, err_type, code, &msg))?;
                s.flush()?;
                let _ = stream.shutdown(Shutdown::Write);
                return Ok(());
            }
        };
        let id = format!(
            "msg_{}",
            random_hex(6).unwrap_or_else(|_| "000000000000".to_string())
        );
        let model_out = format!("{hdr_provider}/{hdr_model}");
        let output_tokens = estimate_tokens(&resp.text);
        write_sse_event(
            s,
            "message_start",
            &json!({
                "type": "message_start",
                "message": {
                    "id": id,
                    "type": "message",
                    "role": "assistant",
                    "model": model_out,
                    "content": [],
                    "stop_reason": Value::Null,
                    "stop_sequence": Value::Null,
                    "usage": { "input_tokens": input_tokens, "output_tokens": 0 },
                }
            }),
        )?;
        write_sse_event(
            s,
            "content_block_start",
            &json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": { "type": "text", "text": "" },
            }),
        )?;
        write_sse_event(
            s,
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": { "type": "text_delta", "text": resp.text },
            }),
        )?;
        write_sse_event(
            s,
            "content_block_stop",
            &json!({ "type": "content_block_stop", "index": 0 }),
        )?;
        write_sse_event(
            s,
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": { "stop_reason": "end_turn", "stop_sequence": Value::Null },
                "usage": { "output_tokens": output_tokens },
            }),
        )?;
        write_sse_event(s, "message_stop", &json!({ "type": "message_stop" }))?;
        s.flush()?;
        let _ = stream.shutdown(Shutdown::Write);
        return Ok(());
    }

    let ProxyExecutionOutput {
        resp,
        provider: hdr_provider,
        model: hdr_model,
        fallbacks: hdr_fallbacks,
    } = match execute_proxy_target(
        home,
        runtime,
        ProxyExecutionInput {
            target: &target,
            router_cfg: router_cfg.as_ref(),
            system_prompt,
            messages,
            max_tokens,
            temperature,
            thinking,
        },
    ) {
        Ok(r) => r,
        Err((status, reason, err_type, code, msg)) => {
            return write_proxy_json(
                stream,
                status,
                reason,
                &proxy_error_payload(PATH, err_type, code, &msg),
                &[],
            );
        }
    };

    let fb_str = hdr_fallbacks.to_string();
    let jeo_headers = [
        ("X-Jeo-Provider", hdr_provider.as_str()),
        ("X-Jeo-Model", hdr_model.as_str()),
        ("X-Jeo-Fallbacks", fb_str.as_str()),
    ];
    let id = format!(
        "msg_{}",
        random_hex(6).unwrap_or_else(|_| "000000000000".to_string())
    );
    let model_out = format!("{hdr_provider}/{hdr_model}");

    let output_tokens = estimate_tokens(&resp.text);

    let payload = json!({
        "id": id,
        "type": "message",
        "role": "assistant",
        "model": model_out,
        "content": [{ "type": "text", "text": resp.text }],
        "stop_reason": "end_turn",
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
        },
    });
    write_proxy_json(stream, 200, "OK", &payload, &jeo_headers)
}

fn handle_models(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    stream: &TcpStream,
) -> Result<(), std::io::Error> {
    let created = unix_now_secs();
    let mut data = Vec::new();
    for id in [
        "router",
        "router:fast",
        "router:coding",
        "router:reasoning",
        "router:cheap",
        "router:local",
    ] {
        data.push(json!({
            "id": id,
            "object": "model",
            "created": created,
            "owned_by": "jeo-bot-router",
        }));
    }
    if let Some(cfg) = load_router_config_for_runtime(home, runtime) {
        for r in cfg.routes {
            if r.enabled {
                data.push(json!({
                    "id": format!("{}/{}", r.provider, r.model),
                    "object": "model",
                    "created": created,
                    "owned_by": r.provider,
                }));
            }
        }
    }
    if let Ok(bots) = home.list_bots() {
        for b in bots {
            data.push(json!({
                "id": format!("bot:{}", b.slug),
                "object": "model",
                "created": created,
                "owned_by": "jeo-bot",
            }));
        }
    }
    write_proxy_json(
        stream,
        200,
        "OK",
        &json!({ "object": "list", "data": data }),
        &[],
    )
}

fn handle_router_status(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    stream: &TcpStream,
) -> Result<(), std::io::Error> {
    let orch = BotOrchestrator::new(home.clone());
    #[cfg(test)]
    if runtime.router_test_loopback {
        if let Some(cfg) = load_router_config_for_runtime(home, runtime) {
            let router = build_router(home, runtime);
            let health_map: BTreeMap<(String, String), _> = if home.db_path().exists() {
                home.open_db()
                    .and_then(|db| db.list_router_health())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|h| ((h.provider.clone(), h.model.clone()), h))
                    .collect()
            } else {
                BTreeMap::new()
            };
            let mut claude_cache = None;
            let mut ollama_cache = BTreeMap::new();
            let mut routes_out = Vec::new();
            let mut avail_count = 0usize;
            for r in &cfg.routes {
                let (available, reason) =
                    router.is_route_available(r, &mut claude_cache, &mut ollama_cache, false, None);
                if available {
                    avail_count += 1;
                }
                let h = health_map.get(&(r.provider.clone(), r.model.clone()));
                let cooldown_until = h.and_then(|row| row.cooldown_until.clone());
                let in_cooldown = cooldown_until.is_some();
                routes_out.push(json!({
                    "provider": r.provider,
                    "model": r.model,
                    "enabled": r.enabled,
                    "available": available,
                    "availability_reason": reason,
                    "priority": r.priority,
                    "cost_tier": r.cost_tier,
                    "consecutive_failures": h.map_or(0, |row| row.consecutive_failures),
                    "in_cooldown": in_cooldown,
                    "cooldown_until": cooldown_until,
                    "total_requests": h.map_or(0, |row| row.total_requests),
                    "total_fallbacks": h.map_or(0, |row| row.total_fallbacks),
                }));
            }
            return write_proxy_json(
                stream,
                200,
                "OK",
                &json!({
                    "configured": true,
                    "strategy": cfg.strategy,
                    "default_profile": cfg.default_profile,
                    "max_fallback_hops": cfg.max_fallback_hops,
                    "total_routes": routes_out.len(),
                    "available_routes": avail_count,
                    "routes": routes_out,
                }),
                &[],
            );
        }
    }
    let _ = runtime;
    match orch.router_status(false, 20, None) {
        Ok(report) => write_proxy_json(stream, 200, "OK", &json!(report), &[]),
        Err(e) => write_proxy_json(
            stream,
            500,
            "Internal Server Error",
            &json!({ "error": redact_secrets(&e.to_string()).text }),
            &[],
        ),
    }
}

fn sanitize_header_value(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_ascii_control())
        .take(128)
        .collect()
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn write_proxy_json(
    mut stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
) -> Result<(), std::io::Error> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let mut buf = Vec::with_capacity(256 + body.len());
    let _ = write!(
        buf,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        let _ = write!(buf, "{k}: {}\r\n", sanitize_header_value(v));
    }
    buf.extend_from_slice(b"\r\n");
    buf.extend_from_slice(&body);
    stream.write_all(&buf)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

fn write_sse_head(
    mut stream: &TcpStream,
    extra_headers: &[(&str, &str)],
) -> Result<(), std::io::Error> {
    let mut header = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n",
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {}\r\n", sanitize_header_value(v)));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    stream.flush()
}

fn write_sse_data(mut stream: &TcpStream, payload: &Value) -> Result<(), std::io::Error> {
    let line = format!(
        "data: {}\n\n",
        serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string())
    );
    stream.write_all(line.as_bytes())
}

fn write_sse_event(
    mut stream: &TcpStream,
    event: &str,
    payload: &Value,
) -> Result<(), std::io::Error> {
    let line = format!(
        "event: {event}\ndata: {}\n\n",
        serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string())
    );
    stream.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bind_server, serve_with_runtime, ServeConfig};
    #[cfg(unix)]
    use jeo_bot_types::CliAgentKind;
    use jeo_bot_types::{AccessMode, BotConfig, RoutingStrategy};
    use std::fs;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    const PROXY_TOKEN: &str = "proxy-secret-token-0123456789abcdef";

    fn send_http(addr: std::net::SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    use std::time::Duration;

    fn spawn_upstream(
        responses: Vec<(u16, &'static str, String)>,
    ) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let cap_c = Arc::clone(&captured);
        let handle = thread::spawn(move || {
            for (status, reason, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end.is_none() {
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    header_end = Some(pos + 4);
                                    let hdr = String::from_utf8_lossy(&buf[..pos]);
                                    for line in hdr.lines() {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                content_len = v.trim().parse().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(end) = header_end {
                                if buf.len() >= end + content_len {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                cap_c
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf).to_string());
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Write);
            }
        });
        (format!("http://{addr}"), captured, handle)
    }

    fn setup_proxy_env(
        prefix: &str,
        routes: Vec<ProviderRouteEntry>,
    ) -> (std::path::PathBuf, BotHome) {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-proxy-{prefix}-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let cfg = RouterConfig {
            version: 1,
            strategy: RoutingStrategy::Priority,
            default_profile: RouterProfile::Default,
            default_thinking: ThinkingLevel::Auto,
            max_fallback_hops: 5,
            default_timeout_secs: None,
            routes,
            updated_at: String::new(),
        };
        // Write directly for test loopback URLs (production save_router_config pins cloud hosts)
        let bytes = serde_json::to_vec_pretty(&cfg).unwrap();
        jeo_bot_store::write_private_file(&home.router_config_path(), &bytes).unwrap();
        let bot = BotConfig {
            version: 1,
            slug: "helper".into(),
            name: "Helper".into(),
            description: "".into(),
            avatar: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: None,
            provider: Some("router".into()),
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
            created_at: jeo_bot_store::now_iso(),
            updated_at: jeo_bot_store::now_iso(),
        };
        home.create_bot(&bot, "Be helpful.").unwrap();
        (base, home)
    }

    fn openai_ok(text: &str) -> String {
        json!({ "choices": [{ "message": { "content": text } }] }).to_string()
    }

    #[test]
    fn proxy_openai_and_anthropic_json_sse_fallback_auth_and_limits() {
        let (u_fail, cap_fail, h_fail) = spawn_upstream(vec![(
            429,
            "Too Many Requests",
            r#"{"error":"rate limited"}"#.into(),
        )]);
        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![
            (200, "OK", openai_ok("openai-json-ok")),
            (200, "OK", openai_ok("openai-sse-ok")),
            (200, "OK", openai_ok("anthropic-json-ok")),
            (200, "OK", openai_ok("anthropic-sse-ok")),
            (200, "OK", openai_ok("bot-route-ok")),
        ]);
        let (u_leak, _cap_leak, h_leak) = spawn_upstream(vec![(
            500,
            "Internal Server Error",
            r#"{"error":"leaked api_key: super-secret-upstream-token-99999"}"#.into(),
        )]);

        let routes = vec![
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "primary".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_fail),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 1,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "backup".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_ok),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 2,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "leaker".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_leak),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 99,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
        ];

        let (base, home) = setup_proxy_env("full", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-openai-only-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(15), runtime);
        });

        // 1. Missing/invalid auth -> 401
        let r_unauth = send_http(addr, "GET /v1/models HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r_unauth.starts_with("HTTP/1.1 401 Unauthorized"));

        let r_bad_auth = send_http(
            addr,
            "GET /v1/router/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer wrong\r\n\r\n",
        );
        assert!(r_bad_auth.starts_with("HTTP/1.1 401 Unauthorized"));

        // 2. Origin CSRF -> 403
        let r_origin = send_http(
            addr,
            &format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(r_origin.starts_with("HTTP/1.1 403 Forbidden"));

        // 3. GET /v1/models
        let r_models = send_http(
            addr,
            &format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(r_models.starts_with("HTTP/1.1 200 OK"));
        assert!(r_models.contains("\"router:coding\""));
        assert!(r_models.contains("\"bot:helper\""));
        assert!(r_models.contains("\"openai/backup\""));

        // 4. OpenAI JSON with 429 -> 200 fallback + X-Jeo-* headers
        let oai_body = json!({
            "model": "router",
            "messages": [{ "role": "user", "content": "hi" }]
        })
        .to_string();
        let r_oai = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{oai_body}",
                oai_body.len()
            ),
        );
        assert!(r_oai.starts_with("HTTP/1.1 200 OK"), "{r_oai}");
        assert!(r_oai.contains("X-Jeo-Provider: openai"));
        assert!(r_oai.contains("X-Jeo-Model: backup"));
        assert!(r_oai.contains("X-Jeo-Fallbacks: 1"));
        assert!(r_oai.contains("openai-json-ok"));

        // 5. OpenAI SSE stream
        let oai_sse_body = json!({
            "model": "openai/backup",
            "stream": true,
            "messages": [{ "role": "user", "content": "stream" }]
        })
        .to_string();
        let r_oai_sse = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{oai_sse_body}",
                oai_sse_body.len()
            ),
        );
        assert!(r_oai_sse.starts_with("HTTP/1.1 200 OK"), "{r_oai_sse}");
        assert!(r_oai_sse.contains("text/event-stream"));
        assert!(r_oai_sse.contains("chat.completion.chunk"));
        assert!(r_oai_sse.contains("openai-sse-ok"));
        assert!(r_oai_sse.contains("data: [DONE]"));

        // 6. Anthropic JSON via x-api-key header
        let ant_body = json!({
            "model": "openai/backup",
            "system": "Be crisp.",
            "max_tokens": 128,
            "messages": [{ "role": "user", "content": "hello" }]
        })
        .to_string();
        let r_ant = send_http(
            addr,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nHost: localhost\r\nx-api-key: {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ant_body}",
                ant_body.len()
            ),
        );
        assert!(r_ant.starts_with("HTTP/1.1 200 OK"), "{r_ant}");
        assert!(r_ant.contains("\"type\":\"message\""));
        assert!(r_ant.contains("X-Jeo-Provider: openai"));
        assert!(r_ant.contains("anthropic-json-ok"));

        // 7. Anthropic SSE via Authorization: Bearer
        let ant_sse_body = json!({
            "model": "openai/backup",
            "stream": true,
            "messages": [{ "role": "user", "content": "hello sse" }]
        })
        .to_string();
        let r_ant_sse = send_http(
            addr,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ant_sse_body}",
                ant_sse_body.len()
            ),
        );
        assert!(r_ant_sse.starts_with("HTTP/1.1 200 OK"), "{r_ant_sse}");
        assert!(r_ant_sse.contains("event: message_start"));
        assert!(r_ant_sse.contains("event: content_block_delta"));
        assert!(r_ant_sse.contains("anthropic-sse-ok"));
        assert!(r_ant_sse.contains("event: message_stop"));

        // 8. bot:<slug> routing
        let bot_body = json!({
            "model": "bot:helper",
            "messages": [{ "role": "user", "content": "bot ping" }]
        })
        .to_string();
        let r_bot = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bot_body}",
                bot_body.len()
            ),
        );
        assert!(r_bot.starts_with("HTTP/1.1 200 OK"), "{r_bot}");
        assert!(r_bot.contains("bot-route-ok"));

        // 9. GET /v1/router/status (no secret values leaked; exposes health & fallback stats)
        let r_status = send_http(
            addr,
            &format!("GET /v1/router/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(r_status.starts_with("HTTP/1.1 200 OK"));
        assert!(r_status.contains("\"total_requests\""));
        assert!(r_status.contains("\"consecutive_failures\""));
        assert!(!r_status.contains("upstream-openai-only-key"));
        assert!(!r_status.contains(PROXY_TOKEN));

        // 10. > 1 MiB body -> 413
        let r_big = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Length: 1048577\r\n\r\n"
            ),
        );
        assert!(
            r_big.starts_with("HTTP/1.1 413 Payload Too Large"),
            "{r_big}"
        );

        // 11. > 128 messages -> 400
        let many_msgs: Vec<Value> = (0..129)
            .map(|i| json!({ "role": "user", "content": format!("m{i}") }))
            .collect();
        let many_body = json!({ "model": "router", "messages": many_msgs }).to_string();
        let r_many = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{many_body}",
                many_body.len()
            ),
        );
        assert!(r_many.starts_with("HTTP/1.1 400 Bad Request"), "{r_many}");

        // 12. Transfer-Encoding -> 501
        let r_te = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
            ),
        );
        assert!(r_te.starts_with("HTTP/1.1 501 Not Implemented"), "{r_te}");

        // 13. Redacted upstream error (zero secret leakage)
        let leak_body = json!({
            "model": "openai/leaker",
            "messages": [{ "role": "user", "content": "trigger error" }]
        })
        .to_string();
        let r_leak = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{leak_body}",
                leak_body.len()
            ),
        );
        assert!(r_leak.starts_with("HTTP/1.1 502 Bad Gateway"), "{r_leak}");
        assert!(!r_leak.contains("super-secret-upstream-token-99999"));

        // 14. Proxy token MUST NEVER have been forwarded upstream
        for req_raw in cap_fail.lock().unwrap().iter() {
            assert!(
                !req_raw.contains(PROXY_TOKEN),
                "proxy token leaked to failed upstream"
            );
        }
        for req_raw in cap_ok.lock().unwrap().iter() {
            assert!(
                !req_raw.contains(PROXY_TOKEN),
                "proxy token leaked to ok upstream"
            );
            assert!(req_raw.contains("upstream-openai-only-key"));
        }

        // 15. Verify proxy token header mismatch fails closed 401
        let r_mismatch = send_http(
            addr,
            &format!(
                "GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nx-api-key: different\r\n\r\n"
            ),
        );
        assert!(
            r_mismatch.starts_with("HTTP/1.1 401 Unauthorized"),
            "{r_mismatch}"
        );

        let _ = srv.join();
        let _ = h_fail.join();
        let _ = h_ok.join();
        let _ = h_leak.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_rate_limit_bucket_is_isolated_from_verified_bucket() {
        let (base, home) = setup_proxy_env("rl", Vec::new());
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 1,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(
                home,
                listener,
                token,
                1,
                Some(3),
                RuntimeIngressConfig::default(),
            );
        });

        // 1st proxy request allowed (1/1)
        let p1 = send_http(
            addr,
            &format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(p1.starts_with("HTTP/1.1 200 OK"));

        // 2nd proxy request rate-limited (429)
        let p2 = send_http(
            addr,
            &format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(p2.starts_with("HTTP/1.1 429 Too Many Requests"));

        // Verified non-proxy endpoint still succeeds (isolated bucket!)
        let v1 = send_http(
            addr,
            &format!("GET /v1/policy HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(v1.starts_with("HTTP/1.1 200 OK"));

        let _ = srv.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_rejects_tools_and_non_text_supports_developer_and_sdk_envelopes() {
        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![
            (200, "OK", openai_ok("dev-role-ok")),
            (200, "OK", openai_ok("multiturn-bot-ok")),
        ]);
        let routes = vec![ProviderRouteEntry {
            provider: "openai".into(),
            model: "ok".into(),
            api_key_env: Some("OPENAI_API_KEY".into()),
            base_url: Some(u_ok),
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 1,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        }];
        let (base, home) = setup_proxy_env("m4-l10", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(12), runtime);
        });

        let post = |path: &str, tok: &str, body: Value| -> String {
            let s = body.to_string();
            send_http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{s}",
                    s.len()
                ),
            )
        };
        let json_body = |raw: &str| -> Value {
            let b = raw.split_once("\r\n\r\n").unwrap().1;
            serde_json::from_str(b).unwrap()
        };

        // 401 SDK error envelopes (OpenAI vs Anthropic)
        let r_oai_401 = post(
            "/v1/chat/completions",
            "wrong",
            json!({"model": "router", "messages": [{"role":"user","content":"hi"}]}),
        );
        assert!(r_oai_401.starts_with("HTTP/1.1 401 Unauthorized"));
        let j_oai_401 = json_body(&r_oai_401);
        assert_eq!(j_oai_401["error"]["type"], "authentication_error");
        assert_eq!(j_oai_401["error"]["code"], "invalid_api_key");

        let r_ant_401 = post(
            "/v1/messages",
            "wrong",
            json!({"model": "router", "messages": [{"role":"user","content":"hi"}]}),
        );
        assert!(r_ant_401.starts_with("HTTP/1.1 401 Unauthorized"));
        let j_ant_401 = json_body(&r_ant_401);
        assert_eq!(j_ant_401["type"], "error");
        assert_eq!(j_ant_401["error"]["type"], "authentication_error");

        // OpenAI rejects tools, image_url, and role: tool with 400 unsupported_feature
        for bad in [
            json!({
                "model": "openai/ok",
                "tools": [{"type": "function", "function": {"name": "ls"}}],
                "messages": [{"role": "user", "content": "hi"}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "https://example.com/a.png"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "tool", "content": "RESULT-DATA"}]
            }),
        ] {
            let r = post("/v1/chat/completions", PROXY_TOKEN, bad);
            assert!(r.starts_with("HTTP/1.1 400 Bad Request"), "{r}");
            let j = json_body(&r);
            assert_eq!(j["error"]["type"], "invalid_request_error");
            assert_eq!(j["error"]["code"], "unsupported_feature");
        }

        // Anthropic rejects tools, tool_result, image, and non-string system with 400
        for bad in [
            json!({
                "model": "openai/ok",
                "tools": [{"name": "read", "input_schema": {"type": "object"}}],
                "messages": [{"role": "user", "content": "hi"}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "tool_result", "tool_use_id": "1", "content": "RESULT-DATA"}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image", "source": {"type": "base64"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "system": 12345,
                "messages": [{"role": "user", "content": "hi"}]
            }),
        ] {
            let r = post("/v1/messages", PROXY_TOKEN, bad);
            assert!(r.starts_with("HTTP/1.1 400 Bad Request"), "{r}");
            let j = json_body(&r);
            assert_eq!(j["type"], "error");
            assert_eq!(j["error"]["type"], "invalid_request_error");
        }

        // OpenAI 413 envelope
        let r_413 = send_http(
            addr,
            &format!("POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Length: 1048577\r\n\r\n"),
        );
        assert!(r_413.starts_with("HTTP/1.1 413 Payload Too Large"));
        assert_eq!(
            json_body(&r_413)["error"]["code"],
            "proxy_request_body_too_large"
        );

        // OpenAI developer role + max_completion_tokens
        let r_dev = post(
            "/v1/chat/completions",
            PROXY_TOKEN,
            json!({
                "model": "openai/ok",
                "max_completion_tokens": 256,
                "messages": [
                    {"role": "developer", "content": "Be brief."},
                    {"role": "user", "content": "ping"}
                ]
            }),
        );
        assert!(r_dev.starts_with("HTTP/1.1 200 OK"), "{r_dev}");
        assert!(r_dev.contains("dev-role-ok"));

        // Multi-turn bot:<slug> preserves full history upstream
        let r_bot = post(
            "/v1/chat/completions",
            PROXY_TOKEN,
            json!({
                "model": "bot:helper",
                "messages": [
                    {"role": "user", "content": "My codename is ZEBRA-42"},
                    {"role": "assistant", "content": "Noted"},
                    {"role": "user", "content": "What is my codename?"}
                ]
            }),
        );
        assert!(r_bot.starts_with("HTTP/1.1 200 OK"), "{r_bot}");

        let caps = cap_ok.lock().unwrap();
        assert_eq!(caps.len(), 2);
        assert!(caps[0].contains("Be brief."), "{}", caps[0]);
        assert!(caps[0].contains("\"max_tokens\":256"), "{}", caps[0]);
        assert!(caps[1].contains("ZEBRA-42"), "{}", caps[1]);
        assert!(caps[1].contains("Noted"), "{}", caps[1]);
        assert!(caps[1].contains("What is my codename?"), "{}", caps[1]);

        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_explicit_route_respects_disabled_cooldown_and_records_health() {
        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![(200, "OK", openai_ok("exp-proxy-ok"))]);
        let routes = vec![
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "off".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_ok.clone()),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 1,
                enabled: false,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "live".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_ok),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 2,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
        ];
        let (base, home) = setup_proxy_env("l8", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let home_srv = home.clone();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home_srv, listener, token, 100, Some(3), runtime);
        });

        let post_model = |m: &str| -> String {
            let body = json!({
                "model": m,
                "messages": [{"role": "user", "content": "hi"}]
            })
            .to_string();
            send_http(
                addr,
                &format!(
                    "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            )
        };

        // Disabled route -> 503 with zero upstream calls
        let r_off = post_model("openai/off");
        assert!(
            r_off.starts_with("HTTP/1.1 503 Service Unavailable"),
            "{r_off}"
        );
        assert_eq!(cap_ok.lock().unwrap().len(), 0);

        // Live explicit route -> 200 and records health + audit
        let r_live = post_model("openai/live");
        assert!(r_live.starts_with("HTTP/1.1 200 OK"), "{r_live}");
        let db = home.open_db().unwrap();
        assert_eq!(db.list_router_health().unwrap().len(), 1);
        assert_eq!(db.list_router_audit(10).unwrap().len(), 1);

        // Trip cooldown -> 503 with zero extra upstream calls
        for _ in 0..3 {
            db.record_router_failure("openai", "live", "http_503", 10, 120, false)
                .unwrap();
        }
        let r_cd = post_model("openai/live");
        assert!(
            r_cd.starts_with("HTTP/1.1 503 Service Unavailable"),
            "{r_cd}"
        );
        assert_eq!(cap_ok.lock().unwrap().len(), 1);

        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_concurrency_cap_preserves_healthz_responsiveness() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener_up = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr_up = listener_up.local_addr().unwrap();
        let entered = Arc::new(AtomicUsize::new(0));
        let entered_c = Arc::clone(&entered);
        thread::spawn(move || {
            for incoming in listener_up.incoming().take(crate::MAX_PROXY_CONNS) {
                let Ok(mut s) = incoming else {
                    break;
                };
                let ent = Arc::clone(&entered_c);
                thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        match s.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                if header_end.is_none() {
                                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                                    {
                                        header_end = Some(pos + 4);
                                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                                        for line in hdr.lines() {
                                            if let Some((k, v)) = line.split_once(':') {
                                                if k.trim().eq_ignore_ascii_case("content-length") {
                                                    content_len = v.trim().parse().unwrap_or(0);
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some(end) = header_end {
                                    if buf.len() >= end + content_len {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    ent.fetch_add(1, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(1200));
                    let body = openai_ok("slow-ok");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes());
                    let _ = s.flush();
                    let _ = s.shutdown(Shutdown::Write);
                });
            }
        });

        let routes = vec![ProviderRouteEntry {
            provider: "openai".into(),
            model: "slow".into(),
            api_key_env: Some("OPENAI_API_KEY".into()),
            base_url: Some(format!("http://{addr_up}")),
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 1,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        }];
        let (base, home) = setup_proxy_env("l12", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(
                home,
                listener,
                token,
                100,
                Some(crate::MAX_PROXY_CONNS + 5),
                runtime,
            );
        });

        let body = json!({
            "model": "openai/slow",
            "messages": [{"role": "user", "content": "slow"}]
        })
        .to_string();
        let req_str = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut workers = Vec::new();
        for _ in 0..crate::MAX_PROXY_CONNS {
            let r = req_str.clone();
            workers.push(thread::spawn(move || send_http(addr, &r)));
        }

        // Wait until all MAX_PROXY_CONNS (16) requests are actively blocked inside upstream.
        let wait_start = std::time::Instant::now();
        while entered.load(Ordering::SeqCst) < crate::MAX_PROXY_CONNS {
            assert!(
                wait_start.elapsed() < Duration::from_secs(5),
                "upstream slots never filled"
            );
            thread::sleep(Duration::from_millis(20));
        }

        // 17th proxy request must get immediate 503 proxy_busy
        let r_busy = send_http(addr, &req_str);
        assert!(
            r_busy.starts_with("HTTP/1.1 503 Service Unavailable"),
            "{r_busy}"
        );
        assert!(r_busy.contains("proxy_busy"), "{r_busy}");

        // N3: 900 KB proxy POST body during slot saturation must receive 503 (not TCP RST)
        let big_pad = "a".repeat(900 * 1024);
        let big_body = json!({
            "model": "openai/slow",
            "messages": [{"role": "user", "content": big_pad}]
        })
        .to_string();
        let big_req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{big_body}",
            big_body.len()
        );
        let r_big_busy = send_http(addr, &big_req);
        assert!(
            r_big_busy.starts_with("HTTP/1.1 503 Service Unavailable"),
            "expected 503 for 900 KB body, got: {}",
            &r_big_busy[..r_big_busy.len().min(200)]
        );
        assert!(r_big_busy.contains("proxy_busy"));

        // N4: GET /v1/models and GET /v1/router/status bypass the 16-slot LLM completion cap
        let r_models = send_http(
            addr,
            &format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(r_models.starts_with("HTTP/1.1 200 OK"), "{r_models}");
        let r_status = send_http(
            addr,
            &format!("GET /v1/router/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\n\r\n"),
        );
        assert!(r_status.starts_with("HTTP/1.1 200 OK"), "{r_status}");

        // /healthz MUST stay fast and return 200 OK while all 16 proxy slots are occupied!
        let h_start = std::time::Instant::now();
        let r_health = send_http(addr, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r_health.starts_with("HTTP/1.1 200 OK"), "{r_health}");
        assert!(h_start.elapsed() < Duration::from_millis(1500));

        for w in workers {
            let resp = w.join().unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        }
        let _ = srv.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_legacy_router_bot_with_saved_model_succeeds() {
        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![(200, "OK", openai_ok("legacy-bot-ok"))]);
        let routes = vec![ProviderRouteEntry {
            provider: "openai".into(),
            model: "ok".into(),
            api_key_env: Some("OPENAI_API_KEY".into()),
            base_url: Some(u_ok),
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 1,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        }];
        let (base, home) = setup_proxy_env("n1-legacy", routes);
        let ws = base.join("ws");
        let legacy = BotConfig {
            version: 1,
            slug: "legacy".into(),
            name: "Legacy".into(),
            description: "".into(),
            avatar: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: Some("opus".into()),
            provider: Some("router".into()),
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
            created_at: jeo_bot_store::now_iso(),
            updated_at: jeo_bot_store::now_iso(),
        };
        home.create_bot(&legacy, "Be helpful.").unwrap();

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(1), runtime);
        });

        let body = json!({
            "model": "bot:legacy",
            "messages": [{"role": "user", "content": "hi"}]
        })
        .to_string();
        let r = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(r.starts_with("HTTP/1.1 200 OK"), "{r}");
        assert!(r.contains("legacy-bot-ok"), "{r}");
        assert_eq!(cap_ok.lock().unwrap().len(), 1);
        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_reasoning_effort_aliases_and_anthropic_thinking_fields() {
        assert_eq!(
            parse_optional_thinking(Some(&json!("none"))).unwrap(),
            Some(ThinkingLevel::Off)
        );
        assert_eq!(
            parse_optional_thinking(Some(&json!("minimal"))).unwrap(),
            Some(ThinkingLevel::Low)
        );
        assert_eq!(
            parse_optional_thinking(Some(&json!("xhigh"))).unwrap(),
            Some(ThinkingLevel::Max)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({ "thinking": { "type": "disabled" } })).unwrap(),
            Some(ThinkingLevel::Off)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({
                "thinking": { "type": "adaptive" },
                "output_config": { "effort": "high" }
            }))
            .unwrap(),
            Some(ThinkingLevel::High)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({
                "thinking": { "type": "adaptive" }
            }))
            .unwrap(),
            Some(ThinkingLevel::Medium)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({
                "thinking": { "type": "between_tools" }
            }))
            .unwrap(),
            Some(ThinkingLevel::Medium)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({
                "thinking": { "type": "between_tools" },
                "output_config": { "effort": "high" }
            }))
            .unwrap(),
            Some(ThinkingLevel::High)
        );
        assert_eq!(
            parse_anthropic_thinking(&json!({
                "thinking": { "type": "enabled", "budget_tokens": 10240 }
            }))
            .unwrap(),
            Some(ThinkingLevel::High)
        );
        assert_eq!(parse_anthropic_thinking(&json!({})).unwrap(), None);
        assert!(parse_anthropic_thinking(&json!({ "thinking": { "type": "bogus" } })).is_err());
    }

    #[test]
    fn r3_m3_proxy_excludes_drafted_skills_from_upstream_prompts() {
        use jeo_bot_policy::{ConfirmIntent, SkillOrigin, SkillState};

        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![
            (200, "OK", openai_ok("openai-ok")),
            (200, "OK", openai_ok("anthropic-ok")),
        ]);
        let routes = vec![ProviderRouteEntry {
            provider: "openai".into(),
            model: "ok".into(),
            api_key_env: Some("OPENAI_API_KEY".into()),
            base_url: Some(u_ok),
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 1,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        }];
        let (base, home) = setup_proxy_env("r3-m3-skills", routes);
        let ws = base.join("ws");
        let bot = BotConfig {
            version: 1,
            slug: "sec".into(),
            name: "Sec".into(),
            description: "".into(),
            avatar: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: None,
            provider: Some("router".into()),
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
            created_at: jeo_bot_store::now_iso(),
            updated_at: jeo_bot_store::now_iso(),
        };
        home.create_bot(&bot, "Be helpful.").unwrap();

        let skills_root = home.bot_dir("sec").join("skills");
        let draft_dir = skills_root.join("draft-skill");
        let active_dir = skills_root.join("active-skill");
        fs::create_dir_all(&draft_dir).unwrap();
        fs::create_dir_all(&active_dir).unwrap();
        fs::write(
            draft_dir.join("SKILL.md"),
            "# draft-skill\nDRAFT_GATEWAY_SECRET_99 draft instructions.\n",
        )
        .unwrap();
        fs::write(
            active_dir.join("SKILL.md"),
            "# active-skill\nACTIVE_GATEWAY_BODY_99 active instructions.\n",
        )
        .unwrap();

        let kg = BotOrchestrator::new(home.clone()).open_kg().unwrap();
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
        kg.register_skill(
            "sec",
            "active-skill",
            "active skill",
            SkillState::Active,
            ConfirmIntent::NoConfirm,
            SkillOrigin::HumanAuthored,
            "manual",
            true,
            false,
            "ahash",
            None,
        )
        .unwrap();
        drop(kg);

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(false))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(2), runtime);
        });

        let body_oai = json!({
            "model": "bot:sec",
            "messages": [{"role": "user", "content": "use draft-skill and active-skill"}]
        })
        .to_string();
        let r_oai = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_oai}",
                body_oai.len()
            ),
        );
        assert!(r_oai.starts_with("HTTP/1.1 200 OK"), "{r_oai}");

        let body_ant = json!({
            "model": "bot:sec",
            "max_tokens": 64,
            "messages": [{"role": "user", "content": "use draft-skill and active-skill"}]
        })
        .to_string();
        let r_ant = send_http(
            addr,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_ant}",
                body_ant.len()
            ),
        );
        assert!(r_ant.starts_with("HTTP/1.1 200 OK"), "{r_ant}");

        let captured = cap_ok.lock().unwrap();
        assert_eq!(captured.len(), 2);
        for req_body in captured.iter() {
            assert!(
                req_body.contains("ACTIVE_GATEWAY_BODY_99"),
                "expected active skill in upstream prompt: {req_body}"
            );
            assert!(
                !req_body.contains("DRAFT_GATEWAY_SECRET_99"),
                "drafted skill leaked into upstream prompt: {req_body}"
            );
        }
        drop(captured);

        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn pass5_l9_proxy_direct_cli_bot_uses_active_managed_profile() {
        use std::os::unix::fs::PermissionsExt;
        struct PathGuard(Option<std::ffi::OsString>);
        impl Drop for PathGuard {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(v) => std::env::set_var("PATH", v),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-proxy-l9-{}-{}",
            std::process::id(),
            jeo_bot_store::now_ms()
        ));
        let ws = base.join("ws");
        let bin_dir = base.join("bins");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();
        let claude_path = bin_dir.join("claude");
        fs::write(
            &claude_path,
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
if [ "$1" = "--help" ]; then echo "--effort"; exit 0; fi
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
echo "{\"result\":\"CLAUDE_ID=${ID}\",\"modelUsage\":{\"sonnet\":{}}}"
exit 0
"#,
        )
        .unwrap();
        let mut perms = fs::metadata(&claude_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&claude_path, perms).unwrap();

        let prev_path = std::env::var_os("PATH");
        let new_path = format!(
            "{}:{}",
            bin_dir.to_string_lossy(),
            prev_path
                .as_deref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        let _guard = PathGuard(prev_path);
        std::env::set_var("PATH", new_path);

        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default()
                .with_bin(
                    jeo_bot_types::CliAgentKind::Claude,
                    claude_path.to_string_lossy().to_string(),
                )
                .with_orca_bin(bin_dir.join("missing-orca").to_string_lossy().to_string()),
        );
        orch.init().unwrap();
        orch.account_add(jeo_bot_bots::AccountAddParams {
            agent: jeo_bot_types::CliAgentKind::Claude,
            label: Some("proxy-acct".into()),
            jeo_provider: None,
            device_auth: false,
            select: true,
            sync_router: false,
            stdout_to_stderr: false,
        })
        .unwrap();
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "ProxyBot".into(),
            slug: Some("pbot".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: Some("sonnet".into()),
            provider: Some("claude-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Claude),
            role: Some(jeo_bot_types::AgentRole::Chat),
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

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = PROXY_TOKEN.to_string();
        let runtime = RuntimeIngressConfig::default();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(1), runtime);
        });
        let req_body = json!({
            "model": "bot:pbot",
            "messages": [{"role": "user", "content": "ping"}]
        })
        .to_string();
        let resp = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{req_body}",
                req_body.len()
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains("CLAUDE_ID=proxy-acct"), "{resp}");
        let _ = srv.join();
        let _ = fs::remove_dir_all(&base);
    }

    /// A host with the bot @nubi, on a machine where only these agents are signed in. Each of
    /// them answers "High at noon.".
    #[cfg(unix)]
    struct AiHost {
        base: std::path::PathBuf,
        home: BotHome,
        bins: jeo_bot_ai::AgentBinaryOverrides,
    }

    #[cfg(unix)]
    impl Drop for AiHost {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[cfg(unix)]
    impl AiHost {
        fn new(signed_in: &[CliAgentKind]) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let base = std::env::temp_dir().join(format!(
                "jeo-bot-proxy-ai-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            let home = BotHome::new(base.join("home"));
            let orch = BotOrchestrator::new(home.clone());
            orch.init().unwrap();
            orch.install_team_templates(&["nubi".to_string()]).unwrap();
            let app = |name: &str, script: &str| {
                let path = base.join(name);
                fs::write(&path, script).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
                path.to_string_lossy().into_owned()
            };
            let signed_out = app("signed-out", "#!/bin/sh\nexit 1\n");
            let ready = app(
                "ready",
                r#"#!/bin/sh
case "$1 $2" in
  "--version "*) echo 1.0; exit 0;;
  "auth status") echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0;;
  "login status") echo 'Logged in using ChatGPT'; exit 0;;
esac
echo '{"result":"High at noon.","modelUsage":{"sonnet":{}}}'
"#,
            );
            let mut bins = jeo_bot_ai::AgentBinaryOverrides::default().with_orca_bin(&signed_out);
            for kind in CliAgentKind::ALL {
                let app = if signed_in.contains(&kind) {
                    &ready
                } else {
                    &signed_out
                };
                bins = bins.with_bin(kind, app);
            }
            Self { base, home, bins }
        }

        fn routes(&self, providers: &[&str]) {
            let routes = providers.iter().map(|p| default_route_for_provider(p));
            let cfg = RouterConfig {
                routes: routes.map(Option::unwrap).collect(),
                ..Default::default()
            };
            self.home.save_router_config(&cfg).unwrap();
        }

        fn ask(&self, path: &str, body: &Value) -> String {
            let runtime = RuntimeIngressConfig {
                router_test_env: Some(BTreeMap::new()),
                test_agent_bins: Some(self.bins.clone()),
                ..Default::default()
            };
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let (home, token) = (self.home.clone(), PROXY_TOKEN.to_string());
            let srv = thread::spawn(move || {
                let _ = serve_with_runtime(home, listener, token, 100, Some(1), runtime);
            });
            let body = body.to_string();
            let head = format!(
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let got = send_http(addr, &(head + &body));
            let _ = srv.join();
            assert!(!got.contains("acknowledged"), "{got}");
            got
        }

        fn chat(&self, model: &str) -> String {
            self.ask("/v1/chat/completions", &chat_with(model))
        }

        /// The program of the owner may ask a bot directly as well.
        fn direct(&self) -> String {
            let body = json!({ "bot": "nubi", "prompt": "hi", "dry_run": false });
            self.ask("/v1/bots", &body)
        }
    }

    #[cfg(unix)]
    fn chat_with(model: &str) -> Value {
        json!({ "model": model, "max_tokens": 9, "messages": [{"role": "user", "content": "hi"}] })
    }

    #[cfg(unix)]
    #[test]
    fn a_client_gets_503_and_no_made_up_answer_when_no_ai_is_connected() {
        let host = AiHost::new(&[]);
        let refused = |got: &str| {
            assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
            assert!(got.contains("no AI is connected"), "{got}");
        };
        let by_bot = host.chat("bot:nubi");
        refused(&by_bot);
        assert!(by_bot.contains("no_provider_configured"), "{by_bot}");
        refused(&host.ask("/v1/messages", &chat_with("bot:nubi")));
        refused(&host.direct());
        // One provider was named, and its key is missing.
        let route = default_route_for_provider("openai").unwrap();
        let named = host.chat(&format!("openai/{}", route.model));
        assert!(named.starts_with("HTTP/1.1 502 "), "{named}");
        // Routes exist, but none of them can answer.
        host.routes(&["openai", "claude-cli"]);
        refused(&host.chat("router"));
        refused(&host.chat("bot:nubi"));
        refused(&host.direct());
    }

    #[cfg(unix)]
    #[test]
    fn a_bot_answers_with_any_connected_ai_before_there_are_routes() {
        for ai in [CliAgentKind::Claude, CliAgentKind::Codex] {
            let host = AiHost::new(&[ai]);
            for got in [host.chat("bot:nubi"), host.direct()] {
                assert!(got.starts_with("HTTP/1.1 200 "), "{ai:?}: {got}");
                assert!(got.contains("High at noon."), "{ai:?}: {got}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_client_hears_that_the_router_leaves_out_the_connected_ai() {
        let host = AiHost::new(&[CliAgentKind::Claude]);
        host.routes(&["openai"]);
        for got in [host.chat("bot:nubi"), host.chat("router"), host.direct()] {
            assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
            assert!(got.contains("provider_not_routed"), "{got}");
            assert!(got.contains("jbs provider select claude-cli"), "{got}");
            assert!(!got.contains("no AI is connected"), "{got}");
        }
    }

    #[test]
    fn n3_zero_route_router_json_falls_through_on_both_proxy_endpoints() {
        use std::io::{Read, Write};
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-proxy-n3-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "AutoBot".into(),
            slug: Some("autobot".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: Some(jeo_bot_types::AgentRole::Chat),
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
        // Zero-route router.json left behind after provider unset
        home.save_router_config(&RouterConfig {
            routes: Vec::new(),
            ..Default::default()
        })
        .unwrap();

        // Mock loopback Anthropic server (handles 2 requests: /v1/chat/completions and /v1/messages)
        let mock_srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_port = mock_srv.local_addr().unwrap().port();
        let mock_handle = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut s, _)) = mock_srv.accept() {
                    let mut req_bytes = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end = loop {
                        match s.read(&mut chunk) {
                            Ok(0) | Err(_) => break None,
                            Ok(n) => {
                                req_bytes.extend_from_slice(&chunk[..n]);
                                if let Some(pos) =
                                    req_bytes.windows(4).position(|w| w == b"\r\n\r\n")
                                {
                                    break Some(pos + 4);
                                }
                            }
                        }
                    };
                    if let Some(hdr_end) = header_end {
                        let hdr_str = String::from_utf8_lossy(&req_bytes[..hdr_end]);
                        let content_len = hdr_str
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.trim()
                                    .eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        while req_bytes.len() < hdr_end + content_len {
                            match s.read(&mut chunk) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                            }
                        }
                    }
                    let body = r#"{"content":[{"type":"text","text":"n3-anthropic-ok"}]}"#;
                    let r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(r.as_bytes());
                    let _ = s.flush();
                    let _ = s.shutdown(std::net::Shutdown::Write);
                }
            }
        });

        let mut env = BTreeMap::new();
        env.insert("ANTHROPIC_API_KEY".into(), "sk-ant-N3TESTKEY123456".into());
        env.insert(
            "ANTHROPIC_BASE_URL".into(),
            format!("http://127.0.0.1:{mock_port}"),
        );
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(env),
            ..Default::default()
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = PROXY_TOKEN.to_string();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(2), runtime);
        });

        let oai_body = json!({
            "model": "bot:autobot",
            "messages": [{"role": "user", "content": "hi"}]
        })
        .to_string();
        let r_oai = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{oai_body}",
                oai_body.len()
            ),
        );
        assert!(r_oai.starts_with("HTTP/1.1 200 OK"), "{r_oai}");
        assert!(r_oai.contains("n3-anthropic-ok"), "{r_oai}");

        let ant_body = json!({
            "model": "bot:autobot",
            "max_tokens": 64,
            "messages": [{"role": "user", "content": "hi"}]
        })
        .to_string();
        let r_ant = send_http(
            addr,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ant_body}",
                ant_body.len()
            ),
        );
        assert!(r_ant.starts_with("HTTP/1.1 200 OK"), "{r_ant}");
        assert!(r_ant.contains("n3-anthropic-ok"), "{r_ant}");

        let _ = srv.join();
        let _ = mock_handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn proxy_sse_emits_headers_and_valid_done_frames() {
        let (u_ok, _cap, h_ok) = spawn_upstream(vec![
            (200, "OK", openai_ok("sse-frame-ok")),
            (500, "Internal Server Error", r#"{"error":"boom"}"#.into()),
        ]);
        let (base, home) = setup_proxy_env(
            "sse-done",
            vec![ProviderRouteEntry {
                provider: "openai".into(),
                model: "gpt-test".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some(u_ok),
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 1,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }],
        );
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-test-key".into());
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let home_bg = home.clone();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(
                home_bg,
                listener,
                token,
                100,
                Some(2),
                RuntimeIngressConfig {
                    router_test_loopback: true,
                    router_test_env: Some(test_env),
                    ..Default::default()
                },
            );
        });

        let ok_body = json!({
            "model": "openai/gpt-test",
            "stream": true,
            "messages": [{ "role": "user", "content": "hi" }]
        })
        .to_string();
        let r_ok = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_body}",
                ok_body.len()
            ),
        );
        assert!(r_ok.starts_with("HTTP/1.1 200 OK"), "{r_ok}");
        assert!(r_ok.contains("Content-Type: text/event-stream"), "{r_ok}");
        assert!(r_ok.contains("sse-frame-ok"), "{r_ok}");
        assert!(r_ok.contains("data: [DONE]\n\n"), "{r_ok}");

        // Upstream failure after SSE headers must emit `event: error` + `data: [DONE]`.
        let r_err = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_body}",
                ok_body.len()
            ),
        );
        assert!(r_err.starts_with("HTTP/1.1 200 OK"), "{r_err}");
        assert!(r_err.contains("Content-Type: text/event-stream"), "{r_err}");
        assert!(r_err.contains("event: error\n"), "{r_err}");
        assert!(r_err.contains("data: [DONE]\n\n"), "{r_err}");

        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }
}
