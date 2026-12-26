//! OpenAI & Anthropic compatible proxy routes served by `jeo-bot serve`.
//!
//! Security contract:
//! - Incoming proxy bearer/`x-api-key` token is verified before entering this module
//!   and is NEVER passed into this module or forwarded upstream.
//! - Body cap (`MAX_PROXY_REQUEST_BODY_BYTES = 1 MiB`), message cap (`MAX_PROXY_MESSAGES = 128`),
//!   `Origin` block, `Transfer-Encoding` rejection, and isolated proxy rate limits are enforced.
//! - All error messages are passed through `env_filter::redact_secrets`.

use crate::RuntimeIngressConfig;
use jeo_bot_ai::{
    default_route_for_provider, ChatMessage, ChatRequest, ChatResponse, SmartRouterProvider,
};
use jeo_bot_bots::{
    assemble_secretary_prompt_with_budget, estimate_tokens, BotOrchestrator, PromptAssemblyContext,
};
use jeo_bot_policy::{
    redact_secrets, validate_bot_slug, validate_router_model_name, validate_router_provider_name,
    MAX_PROXY_MESSAGES,
};
use jeo_bot_store::{random_hex, BotHome};
use jeo_bot_types::{CostTier, ProviderRouteEntry, RouterConfig, RouterProfile};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProxyTarget {
    Router(RouterProfile),
    Bot(String),
    Explicit { provider: String, model: String },
}

pub(crate) fn handle_proxy_request(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    method: &str,
    path: &str,
    body: &[u8],
    stream: &TcpStream,
) -> Result<(), std::io::Error> {
    match (method, path) {
        ("POST", "/v1/chat/completions") => handle_openai_chat(home, runtime, body, stream),
        ("POST", "/v1/messages") => handle_anthropic_messages(home, runtime, body, stream),
        ("GET", "/v1/models") => handle_models(home, runtime, stream),
        ("GET", "/v1/router/status") => handle_router_status(home, runtime, stream),
        _ => write_proxy_json(
            stream,
            404,
            "Not Found",
            &json!({ "error": { "message": "not_found", "type": "invalid_request_error" } }),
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

fn extract_content_text(value: &Value) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Array(blocks) => {
            let mut parts = Vec::new();
            for block in blocks {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    parts.push(text.to_string());
                } else if let Some(s) = block.as_str() {
                    parts.push(s.to_string());
                }
            }
            Ok(parts.join("\n"))
        }
        _ => Err("message content must be a string or array of text blocks".to_string()),
    }
}

fn parse_messages_array(raw: Option<&Value>) -> Result<(Vec<String>, Vec<ChatMessage>), String> {
    let Some(arr) = raw.and_then(Value::as_array) else {
        return Err("missing 'messages' array".to_string());
    };
    if arr.is_empty() {
        return Err("'messages' must not be empty".to_string());
    }
    if arr.len() > MAX_PROXY_MESSAGES as usize {
        return Err(format!(
            "'messages' exceeds limit of {MAX_PROXY_MESSAGES} entries"
        ));
    }
    let mut system_parts = Vec::new();
    let mut chat_msgs = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(role_raw) = item.get("role").and_then(Value::as_str) else {
            return Err("each message must have a string 'role'".to_string());
        };
        let role = role_raw.trim().to_ascii_lowercase();
        if !matches!(role.as_str(), "system" | "user" | "assistant") {
            return Err(format!("unsupported message role '{role}'"));
        }
        let content_val = item
            .get("content")
            .ok_or_else(|| "each message must have 'content'".to_string())?;
        let text = extract_content_text(content_val)?;
        if role == "system" {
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
        return Err("'messages' must contain at least one user or assistant message".to_string());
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
}

struct ProxyExecutionOutput {
    resp: ChatResponse,
    provider: String,
    model: String,
    fallbacks: usize,
}

fn execute_proxy_target(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    input: ProxyExecutionInput<'_>,
) -> Result<ProxyExecutionOutput, (u16, &'static str, String)> {
    let ProxyExecutionInput {
        target,
        router_cfg,
        system_prompt,
        messages,
        max_tokens,
        temperature,
    } = input;
    let last_user_prompt = messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .or_else(|| messages.last())
        .map(|m| m.content.clone())
        .unwrap_or_default();

    let router = build_router(home, runtime);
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
                workspace: None,
                timeout_secs: None,
                fail_on_unconfigured_provider: false,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(*profile),
            };
            let (r, _decision) = router
                .complete(&req)
                .map_err(|e| (502, "Bad Gateway", redact_secrets(&e.to_string()).text))?;
            r
        }
        ProxyTarget::Bot(slug) => {
            let bot = home
                .load_bot(slug)
                .map_err(|e| (404, "Not Found", redact_secrets(&e.to_string()).text))?;
            if bot.paused {
                return Err((409, "Conflict", format!("bot '{slug}' is paused")));
            }
            let recall_hits = home
                .open_db()
                .ok()
                .and_then(|db| {
                    db.search_memories_recall(&last_user_prompt, &bot.slug, 6)
                        .ok()
                })
                .unwrap_or_default();
            let assembled = assemble_secretary_prompt_with_budget(
                home,
                &bot,
                PromptAssemblyContext {
                    user_prompt: &last_user_prompt,
                    extra_skills_dirs: &[],
                    recall_hits: &recall_hits,
                    room_context: None,
                    room_total_messages: None,
                },
            )
            .map_err(|e| {
                (
                    500,
                    "Internal Server Error",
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
            let use_router = bot_provider == Some(jeo_bot_ai::ProviderKind::Router)
                || (bot_provider.is_none() && router_cfg.is_some());
            let req = ChatRequest {
                bot_slug: bot.slug.clone(),
                system_prompt: combined_sys,
                user_prompt: last_user_prompt,
                model: bot.model.clone(),
                provider: bot_provider,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                workspace: Some(bot.workspace.clone()),
                timeout_secs: None,
                fail_on_unconfigured_provider: true,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(RouterProfile::Default),
            };
            if use_router {
                router
                    .complete(&req)
                    .map(|(r, _)| r)
                    .map_err(|e| (502, "Bad Gateway", redact_secrets(&e.to_string()).text))?
            } else {
                jeo_bot_ai::AiRouter::new()
                    .complete(&req)
                    .map_err(|e| (502, "Bad Gateway", redact_secrets(&e.to_string()).text))?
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
                workspace: None,
                timeout_secs: None,
                fail_on_unconfigured_provider: false,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(RouterProfile::Default),
            };
            router
                .complete_explicit_route(&route, &req)
                .map_err(|e| (502, "Bad Gateway", redact_secrets(&e.to_string()).text))?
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
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": { "message": "invalid_json_body", "type": "invalid_request_error" } }),
                &[],
            );
        }
    };
    let router_cfg = load_router_config_for_runtime(home, runtime);
    let model_raw = parsed["model"].as_str().unwrap_or("");
    let target = match parse_proxy_model_target(model_raw, router_cfg.as_ref()) {
        Ok(t) => t,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": { "message": redact_secrets(&msg).text, "type": "invalid_request_error" } }),
                &[],
            );
        }
    };
    let (system_parts, messages) = match parse_messages_array(parsed.get("messages")) {
        Ok(res) => res,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": { "message": redact_secrets(&msg).text, "type": "invalid_request_error" } }),
                &[],
            );
        }
    };
    let max_tokens = match parse_optional_max_tokens(parsed.get("max_tokens")) {
        Ok(v) => v,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": { "message": redact_secrets(&msg).text, "type": "invalid_request_error" } }),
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
                &json!({ "error": { "message": redact_secrets(&msg).text, "type": "invalid_request_error" } }),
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
        },
    ) {
        Ok(r) => r,
        Err((status, reason, msg)) => {
            return write_proxy_json(
                stream,
                status,
                reason,
                &json!({ "error": { "message": msg, "type": "upstream_error" } }),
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

    if want_stream {
        let mut s = stream;
        write_sse_head(s, &jeo_headers)?;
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
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "invalid_json_body" } }),
                &[],
            );
        }
    };
    let router_cfg = load_router_config_for_runtime(home, runtime);
    let model_raw = parsed["model"].as_str().unwrap_or("");
    let target = match parse_proxy_model_target(model_raw, router_cfg.as_ref()) {
        Ok(t) => t,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": redact_secrets(&msg).text } }),
                &[],
            );
        }
    };
    let (mut system_parts, messages) = match parse_messages_array(parsed.get("messages")) {
        Ok(res) => res,
        Err(msg) => {
            return write_proxy_json(
                stream,
                400,
                "Bad Request",
                &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": redact_secrets(&msg).text } }),
                &[],
            );
        }
    };
    if let Some(sys_val) = parsed.get("system") {
        if let Ok(sys_text) = extract_content_text(sys_val) {
            if !sys_text.trim().is_empty() {
                system_parts.insert(0, sys_text);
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
                &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": redact_secrets(&msg).text } }),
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
                &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": redact_secrets(&msg).text } }),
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
        },
    ) {
        Ok(r) => r,
        Err((status, reason, msg)) => {
            return write_proxy_json(
                stream,
                status,
                reason,
                &json!({ "type": "error", "error": { "type": "api_error", "message": msg } }),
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
    if want_stream {
        let mut s = stream;
        write_sse_head(s, &jeo_headers)?;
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
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {}\r\n", sanitize_header_value(v)));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    stream.write_all(&body)?;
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
            max_fallback_hops: 5,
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
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: None,
            provider: Some("router".into()),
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
            },
        ];

        let (base, home) = setup_proxy_env("full", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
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
}
