//! OpenAI & Anthropic compatible proxy routes served by `jeo-bot serve`.
//!
//! Security contract:
//! - Incoming proxy bearer/`x-api-key` token is verified before entering this module
//!   and is NEVER passed into this module or forwarded upstream.
//! - Body cap (`MAX_PROXY_REQUEST_BODY_BYTES = 1 MiB`), message cap (`MAX_PROXY_MESSAGES = 128`),
//!   `Origin` block, `Transfer-Encoding` rejection, and isolated proxy rate limits are enforced.
//! - All error messages are passed through `env_filter::redact_secrets`.

use crate::RuntimeIngressConfig;
#[cfg(not(test))]
use jeo_bot_ai::verify_runtime_dns_not_private;
use jeo_bot_ai::{
    default_route_for_provider, resolve_router_timeout_secs, AiError, ChatMessage, ChatRequest,
    ChatResponse, ContentPart, ImageSource, SmartRouterProvider, ToolCall, ToolChoice,
    ToolDefinition,
};
use jeo_bot_bots::{estimate_tokens, BotOrchestrator};
use jeo_bot_policy::{
    redact_secrets, validate_bot_slug, validate_public_https_url_ssrf, validate_router_model_name,
    validate_router_provider_name, MAX_PROXY_IMAGES_PER_REQUEST as POLICY_MAX_PROXY_IMAGES,
    MAX_PROXY_IMAGE_DECODED_BYTES as POLICY_MAX_PROXY_IMAGE_BYTES, MAX_PROXY_MESSAGES,
    MAX_PROXY_REQUEST_BODY_BYTES, MAX_PROXY_TOOLS as POLICY_MAX_PROXY_TOOLS,
    MAX_PROXY_TOOL_DESCRIPTION_CHARS,
    MAX_PROXY_TOOL_SCHEMA_BYTES as POLICY_MAX_PROXY_TOOL_SCHEMA_BYTES,
    MAX_PROXY_TOTAL_TOOLS_BYTES as POLICY_MAX_PROXY_TOTAL_TOOLS_BYTES,
};

pub const MAX_PROXY_TOOLS: usize = POLICY_MAX_PROXY_TOOLS as usize;
pub const MAX_PROXY_TOOL_SCHEMA_BYTES: usize = POLICY_MAX_PROXY_TOOL_SCHEMA_BYTES as usize;
pub const MAX_PROXY_TOTAL_TOOLS_BYTES: usize = POLICY_MAX_PROXY_TOTAL_TOOLS_BYTES as usize;
pub const MAX_PROXY_IMAGE_DECODED_BYTES: usize = POLICY_MAX_PROXY_IMAGE_BYTES as usize;
pub const MAX_PROXY_IMAGES_PER_REQUEST: usize = POLICY_MAX_PROXY_IMAGES as usize;

fn body_contains_image_hint(body: &[u8]) -> bool {
    let hay = String::from_utf8_lossy(body);
    hay.contains("\"image_url\"") || hay.contains("\"image\"") || hay.contains("data:image/")
}

fn messages_have_images(messages: &[ChatMessage]) -> bool {
    messages.iter().any(|m| {
        m.parts.iter().any(|p| match p {
            ContentPart::Image { .. } => true,
            ContentPart::ToolResult { images, .. } => !images.is_empty(),
            _ => false,
        })
    })
}

/// N13: Count exact validated base64 image bytes so non-image text payloads stay strictly
/// capped at `MAX_PROXY_REQUEST_BODY_BYTES` (1 MiB) even when an image block is attached.
fn sum_validated_image_data_bytes(messages: &[ChatMessage]) -> usize {
    let mut total = 0usize;
    for m in messages {
        for p in &m.parts {
            match p {
                ContentPart::Image {
                    source: jeo_bot_ai::ImageSource::Base64 { data, .. },
                } => {
                    total = total.saturating_add(data.len());
                }
                ContentPart::ToolResult { images, .. } => {
                    for img in images {
                        if let jeo_bot_ai::ImageSource::Base64 { data, .. } = img {
                            total = total.saturating_add(data.len());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    total
}

fn is_known_non_vision_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let short = lower.rsplit('/').next().unwrap_or(lower.as_str());
    matches!(
        short,
        "deepseek-chat" | "deepseek-reasoner" | "gpt-3.5-turbo" | "o1-mini"
    ) || short.starts_with("gpt-3.5-turbo-")
}

fn extract_tool_description_checked(
    val: Option<&Value>,
    tool_name: &str,
) -> Result<Option<String>, ProxyInputError> {
    let Some(raw) = val.and_then(Value::as_str) else {
        return Ok(None);
    };
    let len = raw.chars().count();
    if len > MAX_PROXY_TOOL_DESCRIPTION_CHARS as usize {
        return Err(ProxyInputError::invalid(format!(
            "tool '{tool_name}' description exceeds limit of {MAX_PROXY_TOOL_DESCRIPTION_CHARS} characters"
        )));
    }
    Ok(Some(raw.to_string()))
}
use jeo_bot_store::{random_hex, BotHome};
use jeo_bot_types::{CostTier, ProviderRouteEntry, RouterConfig, RouterProfile, ThinkingLevel};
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

fn sanitize_tool_name(raw: &str) -> Result<String, ProxyInputError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(ProxyInputError::invalid(
            "tool name must be 1..=64 ASCII alphanumeric, underscore, or hyphen characters",
        ));
    }
    Ok(trimmed.to_string())
}

fn is_allowed_image_media_type(mt: &str) -> Option<&'static str> {
    match mt.trim().to_ascii_lowercase().as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/webp" => Some("image/webp"),
        "image/gif" => Some("image/gif"),
        _ => None,
    }
}

/// Pure-Rust strict base64 syntax & decoded length validator (zero external crates).
fn validate_base64_decoded_len(raw: &str) -> Result<usize, ProxyInputError> {
    let cleaned: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(ProxyInputError::invalid("empty base64 image payload"));
    }
    let bytes = cleaned.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(ProxyInputError::invalid(
            "invalid base64 image payload length",
        ));
    }
    let mut pad = 0usize;
    if bytes.ends_with(b"==") {
        pad = 2;
    } else if bytes.ends_with(b"=") {
        pad = 1;
    }
    let data_end = bytes.len() - pad;
    for &b in &bytes[..data_end] {
        let ok = b.is_ascii_alphanumeric() || b == b'+' || b == b'/';
        if !ok {
            return Err(ProxyInputError::invalid(
                "invalid character in base64 image payload",
            ));
        }
    }
    let decoded_len = (bytes.len() / 4) * 3 - pad;
    if decoded_len == 0 {
        return Err(ProxyInputError::invalid("empty decoded base64 image"));
    }
    if decoded_len > MAX_PROXY_IMAGE_DECODED_BYTES {
        return Err(ProxyInputError::invalid(format!(
            "decoded image exceeds limit of {MAX_PROXY_IMAGE_DECODED_BYTES} bytes"
        )));
    }
    Ok(decoded_len)
}

fn parse_image_data_url(raw: &str) -> Result<(String, String), ProxyInputError> {
    let Some(rest) = raw.strip_prefix("data:") else {
        return Err(ProxyInputError::unsupported("unsupported image URL scheme"));
    };
    let Some((meta, b64_data)) = rest.split_once(',') else {
        return Err(ProxyInputError::invalid("malformed image data URL"));
    };
    let Some(mime_raw) = meta.strip_suffix(";base64") else {
        return Err(ProxyInputError::unsupported(
            "image data URLs must use ;base64 encoding",
        ));
    };
    let media_type = is_allowed_image_media_type(mime_raw).ok_or_else(|| {
        ProxyInputError::unsupported(
            "unsupported image media type (allowed: image/png, image/jpeg, image/webp, image/gif)",
        )
    })?;
    let clean_b64: String = b64_data
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    validate_base64_decoded_len(&clean_b64)?;
    Ok((media_type.to_string(), clean_b64))
}

fn validate_proxy_image_url(raw: &str) -> Result<String, ProxyInputError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProxyInputError::invalid("empty image URL"));
    }
    if trimmed.starts_with("data:") {
        let _ = parse_image_data_url(trimmed)?;
        return Ok(trimmed.to_string());
    }
    validate_public_https_url_ssrf(trimmed)
        .map_err(|r| ProxyInputError::unsupported(format!("SSRF blocked image URL: {r}")))?;
    #[cfg(not(test))]
    verify_runtime_dns_not_private(trimmed)
        .map_err(|r| ProxyInputError::unsupported(format!("SSRF blocked image URL: {r}")))?;
    Ok(trimmed.to_string())
}

fn parse_openai_tools(
    parsed: &Value,
) -> Result<(Vec<ToolDefinition>, Option<ToolChoice>), ProxyInputError> {
    for legacy in ["functions", "function_call"] {
        if let Some(val) = parsed.get(legacy) {
            if !val.is_null() && val.as_array().is_none_or(|a| !a.is_empty()) {
                return Err(ProxyInputError::unsupported(format!(
                    "unsupported_feature: legacy '{legacy}' is not supported; use 'tools'/'tool_choice'"
                )));
            }
        }
    }
    let mut defs = Vec::new();
    let mut total_bytes = 0usize;
    if let Some(tools_val) = parsed.get("tools") {
        if !tools_val.is_null() {
            let arr = tools_val
                .as_array()
                .ok_or_else(|| ProxyInputError::invalid("'tools' must be an array"))?;
            if arr.len() > MAX_PROXY_TOOLS {
                return Err(ProxyInputError::invalid(format!(
                    "'tools' exceeds limit of {MAX_PROXY_TOOLS}"
                )));
            }
            for item in arr {
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                if kind != "function" {
                    return Err(ProxyInputError::unsupported(
                        "only type='function' tool definitions are supported",
                    ));
                }
                let func = item
                    .get("function")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        ProxyInputError::invalid("tool definition missing 'function' object")
                    })?;
                let name =
                    sanitize_tool_name(func.get("name").and_then(Value::as_str).unwrap_or(""))?;
                let description = extract_tool_description_checked(func.get("description"), &name)?;
                let schema = func
                    .get("parameters")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object"}));
                let schema_len = serde_json::to_vec(&schema)
                    .map(|v| v.len())
                    .unwrap_or(usize::MAX);
                if schema_len > MAX_PROXY_TOOL_SCHEMA_BYTES {
                    return Err(ProxyInputError::invalid(format!(
                        "tool '{name}' schema exceeds {MAX_PROXY_TOOL_SCHEMA_BYTES} bytes"
                    )));
                }
                total_bytes = total_bytes.saturating_add(schema_len);
                if total_bytes > MAX_PROXY_TOTAL_TOOLS_BYTES {
                    return Err(ProxyInputError::invalid(format!(
                        "total tools schema exceeds {MAX_PROXY_TOTAL_TOOLS_BYTES} bytes"
                    )));
                }
                defs.push(ToolDefinition {
                    name,
                    description,
                    input_schema: schema,
                });
            }
        }
    }
    let choice = match parsed.get("tool_choice") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(ToolChoice::Auto),
            "none" => Some(ToolChoice::None),
            "required" | "any" => Some(ToolChoice::Required),
            _ => {
                return Err(ProxyInputError::invalid(
                    "invalid 'tool_choice' string (expected: auto, none, required)",
                ));
            }
        },
        Some(Value::Object(obj)) => {
            if let Some(name) = obj
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
            {
                Some(ToolChoice::Function {
                    name: sanitize_tool_name(name)?,
                })
            } else {
                return Err(ProxyInputError::invalid(
                    "object 'tool_choice' must specify function.name",
                ));
            }
        }
        Some(_) => {
            return Err(ProxyInputError::invalid("invalid 'tool_choice' type"));
        }
    };
    Ok((defs, choice))
}

fn parse_anthropic_tools(
    parsed: &Value,
) -> Result<(Vec<ToolDefinition>, Option<ToolChoice>), ProxyInputError> {
    let mut defs = Vec::new();
    let mut total_bytes = 0usize;
    if let Some(tools_val) = parsed.get("tools") {
        if !tools_val.is_null() {
            let arr = tools_val
                .as_array()
                .ok_or_else(|| ProxyInputError::invalid("'tools' must be an array"))?;
            if arr.len() > MAX_PROXY_TOOLS {
                return Err(ProxyInputError::invalid(format!(
                    "'tools' exceeds limit of {MAX_PROXY_TOOLS}"
                )));
            }
            for item in arr {
                let obj = item
                    .as_object()
                    .ok_or_else(|| ProxyInputError::invalid("each tool must be an object"))?;
                // S-L7: Reject Anthropic server tools instead of silently flattening into custom functions.
                if let Some(kind) = obj.get("type").and_then(Value::as_str) {
                    if !kind.eq_ignore_ascii_case("custom") {
                        let safe_kind = sanitize_block_type_label(kind);
                        return Err(ProxyInputError::unsupported(format!(
                            "unsupported_feature: Anthropic server tool type '{safe_kind}' is not supported"
                        )));
                    }
                }
                let name =
                    sanitize_tool_name(obj.get("name").and_then(Value::as_str).unwrap_or(""))?;
                let description = extract_tool_description_checked(obj.get("description"), &name)?;
                let schema = obj
                    .get("input_schema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object"}));
                let schema_len = serde_json::to_vec(&schema)
                    .map(|v| v.len())
                    .unwrap_or(usize::MAX);
                if schema_len > MAX_PROXY_TOOL_SCHEMA_BYTES {
                    return Err(ProxyInputError::invalid(format!(
                        "tool '{name}' input_schema exceeds {MAX_PROXY_TOOL_SCHEMA_BYTES} bytes"
                    )));
                }
                total_bytes = total_bytes.saturating_add(schema_len);
                if total_bytes > MAX_PROXY_TOTAL_TOOLS_BYTES {
                    return Err(ProxyInputError::invalid(format!(
                        "total tools schema exceeds {MAX_PROXY_TOTAL_TOOLS_BYTES} bytes"
                    )));
                }
                defs.push(ToolDefinition {
                    name,
                    description,
                    input_schema: schema,
                });
            }
        }
    }
    let choice = match parsed.get("tool_choice") {
        None | Some(Value::Null) => None,
        Some(Value::Object(obj)) => {
            match obj
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "auto" => Some(ToolChoice::Auto),
                "any" => Some(ToolChoice::Required),
                "none" => Some(ToolChoice::None),
                "tool" => {
                    let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
                    Some(ToolChoice::Function {
                        name: sanitize_tool_name(name)?,
                    })
                }
                _ => {
                    return Err(ProxyInputError::invalid(
                        "invalid Anthropic 'tool_choice.type'",
                    ))
                }
            }
        }
        Some(_) => {
            return Err(ProxyInputError::invalid(
                "Anthropic 'tool_choice' must be an object",
            ));
        }
    };
    Ok((defs, choice))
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
                        "unsupported_feature: only text content blocks are allowed in system prompts",
                    ));
                };
                let btype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if btype != "text" {
                    let label = sanitize_block_type_label(btype);
                    return Err(ProxyInputError::unsupported(format!(
                        "unsupported_feature: content block type '{label}' is not supported in system prompts"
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

fn extract_message_content_parts(
    value: &Value,
    anthropic_mode: bool,
    image_count: &mut usize,
) -> Result<(String, Vec<ContentPart>), ProxyInputError> {
    match value {
        Value::String(s) => Ok((s.clone(), Vec::new())),
        Value::Null => Ok((String::new(), Vec::new())),
        Value::Array(blocks) => {
            let mut text_parts = Vec::new();
            let mut out_parts = Vec::new();
            for block in blocks {
                let Some(obj) = block.as_object() else {
                    return Err(ProxyInputError::invalid("content block must be an object"));
                };
                let btype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                match btype {
                    "text" => {
                        let Some(text) = obj.get("text").and_then(Value::as_str) else {
                            return Err(ProxyInputError::invalid(
                                "text block must include string 'text'",
                            ));
                        };
                        text_parts.push(text.to_string());
                        out_parts.push(ContentPart::Text {
                            text: text.to_string(),
                        });
                    }
                    "image_url" if !anthropic_mode => {
                        *image_count += 1;
                        if *image_count > MAX_PROXY_IMAGES_PER_REQUEST {
                            return Err(ProxyInputError::invalid(format!(
                                "exceeded max images per request ({MAX_PROXY_IMAGES_PER_REQUEST})"
                            )));
                        }
                        let url_raw = obj
                            .get("image_url")
                            .and_then(|u| u.get("url").or(Some(u)))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if url_raw.starts_with("data:") {
                            let (media_type, data) = parse_image_data_url(url_raw)?;
                            out_parts.push(ContentPart::Image {
                                source: ImageSource::Base64 { media_type, data },
                            });
                        } else {
                            let safe_url = validate_proxy_image_url(url_raw)?;
                            out_parts.push(ContentPart::Image {
                                source: ImageSource::Url { url: safe_url },
                            });
                        }
                    }
                    "image" if anthropic_mode => {
                        *image_count += 1;
                        if *image_count > MAX_PROXY_IMAGES_PER_REQUEST {
                            return Err(ProxyInputError::invalid(format!(
                                "exceeded max images per request ({MAX_PROXY_IMAGES_PER_REQUEST})"
                            )));
                        }
                        let src =
                            obj.get("source")
                                .and_then(Value::as_object)
                                .ok_or_else(|| {
                                    ProxyInputError::invalid("image block missing 'source' object")
                                })?;
                        match src.get("type").and_then(Value::as_str).unwrap_or("") {
                            "base64" => {
                                let mt = is_allowed_image_media_type(
                                    src.get("media_type").and_then(Value::as_str).unwrap_or(""),
                                )
                                .ok_or_else(|| {
                                    ProxyInputError::unsupported(
                                        "unsupported image media_type (allowed: png, jpeg, webp, gif)",
                                    )
                                })?;
                                let raw_data =
                                    src.get("data").and_then(Value::as_str).unwrap_or("");
                                let clean_b64: String = raw_data
                                    .chars()
                                    .filter(|c| !c.is_ascii_whitespace())
                                    .collect();
                                validate_base64_decoded_len(&clean_b64)?;
                                out_parts.push(ContentPart::Image {
                                    source: ImageSource::Base64 {
                                        media_type: mt.to_string(),
                                        data: clean_b64,
                                    },
                                });
                            }
                            "url" => {
                                let url_raw = src.get("url").and_then(Value::as_str).unwrap_or("");
                                let safe_url = validate_proxy_image_url(url_raw)?;
                                out_parts.push(ContentPart::Image {
                                    source: ImageSource::Url { url: safe_url },
                                });
                            }
                            _ => {
                                return Err(ProxyInputError::unsupported(
                                    "image source.type must be 'base64' or 'url'",
                                ));
                            }
                        }
                    }
                    "tool_use" if anthropic_mode => {
                        let id = obj
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .ok_or_else(|| {
                                ProxyInputError::invalid("tool_use block missing string 'id'")
                            })?;
                        let name = sanitize_tool_name(
                            obj.get("name").and_then(Value::as_str).unwrap_or(""),
                        )?;
                        let input = obj.get("input").cloned().unwrap_or_else(|| json!({}));
                        out_parts.push(ContentPart::ToolUse {
                            id: id.to_string(),
                            name,
                            input,
                        });
                    }
                    "tool_result" if anthropic_mode => {
                        let tool_use_id = obj
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .ok_or_else(|| {
                                ProxyInputError::invalid(
                                    "tool_result block missing string 'tool_use_id'",
                                )
                            })?;
                        // S-H6: Parse tool_result array content preserving text AND validated images
                        // (NEVER calling extract_content_text which blamed "system prompts"!).
                        let (content, tr_images) = match obj.get("content") {
                            Some(Value::String(s)) => (s.clone(), Vec::new()),
                            Some(Value::Null) | None => (String::new(), Vec::new()),
                            Some(Value::Array(blocks)) => {
                                let mut texts = Vec::new();
                                let mut imgs = Vec::new();
                                for blk in blocks {
                                    let Some(bobj) = blk.as_object() else {
                                        return Err(ProxyInputError::invalid(
                                            "tool_result content block must be an object",
                                        ));
                                    };
                                    let bt = bobj.get("type").and_then(Value::as_str).unwrap_or("");
                                    match bt {
                                        "text" => {
                                            let t = bobj
                                                .get("text")
                                                .and_then(Value::as_str)
                                                .ok_or_else(|| {
                                                    ProxyInputError::invalid(
                                                        "tool_result text block missing string 'text'",
                                                    )
                                                })?;
                                            texts.push(t.to_string());
                                        }
                                        "image" => {
                                            *image_count += 1;
                                            if *image_count > MAX_PROXY_IMAGES_PER_REQUEST {
                                                return Err(ProxyInputError::invalid(format!(
                                                    "exceeded max images per request ({MAX_PROXY_IMAGES_PER_REQUEST})"
                                                )));
                                            }
                                            let src = bobj
                                                .get("source")
                                                .and_then(Value::as_object)
                                                .ok_or_else(|| {
                                                    ProxyInputError::invalid(
                                                        "tool_result image block missing 'source' object",
                                                    )
                                                })?;
                                            match src
                                                .get("type")
                                                .and_then(Value::as_str)
                                                .unwrap_or("")
                                            {
                                                "base64" => {
                                                    let mt = is_allowed_image_media_type(
                                                        src.get("media_type")
                                                            .and_then(Value::as_str)
                                                            .unwrap_or(""),
                                                    )
                                                    .ok_or_else(|| {
                                                        ProxyInputError::unsupported(
                                                            "unsupported tool_result image media_type (allowed: png, jpeg, webp, gif)",
                                                        )
                                                    })?;
                                                    let raw_data = src
                                                        .get("data")
                                                        .and_then(Value::as_str)
                                                        .unwrap_or("");
                                                    let clean_b64: String = raw_data
                                                        .chars()
                                                        .filter(|c| !c.is_ascii_whitespace())
                                                        .collect();
                                                    validate_base64_decoded_len(&clean_b64)?;
                                                    imgs.push(ImageSource::Base64 {
                                                        media_type: mt.to_string(),
                                                        data: clean_b64,
                                                    });
                                                }
                                                "url" => {
                                                    let url_raw = src
                                                        .get("url")
                                                        .and_then(Value::as_str)
                                                        .unwrap_or("");
                                                    let safe_url =
                                                        validate_proxy_image_url(url_raw)?;
                                                    imgs.push(ImageSource::Url { url: safe_url });
                                                }
                                                _ => {
                                                    return Err(ProxyInputError::unsupported(
                                                        "tool_result image source.type must be 'base64' or 'url'",
                                                    ));
                                                }
                                            }
                                        }
                                        other => {
                                            let label = sanitize_block_type_label(other);
                                            return Err(ProxyInputError::unsupported(format!(
                                                "unsupported_feature: tool_result block type '{label}' is not supported"
                                            )));
                                        }
                                    }
                                }
                                (texts.join("\n"), imgs)
                            }
                            Some(_) => {
                                return Err(ProxyInputError::invalid(
                                    "tool_result 'content' must be a string or array of text/image blocks",
                                ));
                            }
                        };
                        let is_error = obj
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        out_parts.push(ContentPart::ToolResult {
                            tool_use_id: tool_use_id.to_string(),
                            content,
                            images: tr_images,
                            is_error,
                        });
                    }
                    other => {
                        let label = sanitize_block_type_label(other);
                        return Err(ProxyInputError::unsupported(format!(
                            "unsupported_feature: content block type '{label}' is not supported"
                        )));
                    }
                }
            }
            Ok((text_parts.join("\n"), out_parts))
        }
        _ => Err(ProxyInputError::invalid(
            "message content must be a string or array of content blocks",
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
    let anthropic_mode = !allow_developer_role;
    let mut system_parts = Vec::new();
    let mut chat_msgs = Vec::with_capacity(arr.len());
    let mut image_count = 0usize;
    for item in arr {
        let Some(role_raw) = item.get("role").and_then(Value::as_str) else {
            return Err(ProxyInputError::invalid(
                "each message must have a string 'role'",
            ));
        };
        let role = role_raw.trim().to_ascii_lowercase();
        if role == "function" {
            return Err(ProxyInputError::unsupported(
                "unsupported_feature: legacy 'function' message role is not supported",
            ));
        }
        if let Some(fc) = item.get("function_call") {
            if !fc.is_null() {
                return Err(ProxyInputError::unsupported(
                    "unsupported_feature: legacy 'function_call' is not supported",
                ));
            }
        }
        let is_system_role = role == "system" || (allow_developer_role && role == "developer");
        if !is_system_role && !matches!(role.as_str(), "user" | "assistant" | "tool") {
            return Err(ProxyInputError::invalid(format!(
                "unsupported message role '{role}'"
            )));
        }
        if is_system_role {
            let content_val = item
                .get("content")
                .ok_or_else(|| ProxyInputError::invalid("each message must have 'content'"))?;
            let text = extract_content_text(content_val)?;
            if !text.trim().is_empty() {
                system_parts.push(text);
            }
            continue;
        }
        let content_val = item.get("content").unwrap_or(&Value::Null);
        let (text, parts) =
            extract_message_content_parts(content_val, anthropic_mode, &mut image_count)?;
        let mut tool_calls = Vec::new();
        if let Some(tc_arr) = item.get("tool_calls").and_then(Value::as_array) {
            for tc in tc_arr {
                let id = tc
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        ProxyInputError::invalid("tool_call entry missing string 'id'")
                    })?;
                let func = tc
                    .get("function")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        ProxyInputError::invalid("tool_call entry missing 'function' object")
                    })?;
                let name =
                    sanitize_tool_name(func.get("name").and_then(Value::as_str).unwrap_or(""))?;
                let args_val = match func.get("arguments") {
                    Some(Value::String(s)) => serde_json::from_str::<Value>(s)
                        .unwrap_or_else(|_| Value::String(s.clone())),
                    Some(v) => v.clone(),
                    None => json!({}),
                };
                tool_calls.push(ToolCall {
                    id: id.to_string(),
                    name,
                    arguments: args_val,
                });
            }
        }
        let tool_call_id = if role == "tool" {
            let id = item
                .get("tool_call_id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    ProxyInputError::invalid("role='tool' message requires 'tool_call_id'")
                })?;
            Some(id.to_string())
        } else {
            item.get("tool_call_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        chat_msgs.push(ChatMessage {
            role,
            content: text,
            parts,
            tool_calls,
            tool_call_id,
        });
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
    tools: Vec<ToolDefinition>,
    tool_choice: Option<ToolChoice>,
    parallel_tool_calls: Option<bool>,
}

fn map_ai_err_to_proxy(e: AiError) -> (u16, &'static str, &'static str, &'static str, String) {
    match e {
        AiError::UnsupportedCapability { message, .. } => (
            422,
            "Unprocessable Entity",
            "invalid_request_error",
            "unsupported_capability",
            redact_secrets(&message).text,
        ),
        AiError::Router(ref msg) if msg.contains("disabled") || msg.contains("cooldown") => (
            503,
            "Service Unavailable",
            "overloaded_error",
            "route_unavailable",
            redact_secrets(msg).text,
        ),
        other => (
            502,
            "Bad Gateway",
            "api_error",
            "upstream_error",
            redact_secrets(&other.to_string()).text,
        ),
    }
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
) -> Result<ProxyExecutionOutput, (u16, &'static str, &'static str, &'static str, String)> {
    let ProxyExecutionInput {
        target,
        router_cfg,
        system_prompt,
        messages,
        max_tokens,
        temperature,
        thinking,
        tools,
        tool_choice,
        parallel_tool_calls,
    } = input;
    let last_user_prompt = messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .or_else(|| messages.last())
        .map(|m| m.content.clone())
        .unwrap_or_default();

    let orch = BotOrchestrator::new(home.clone());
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
                user_prompt: last_user_prompt.clone(),
                model: None,
                provider: Some(jeo_bot_ai::ProviderKind::Router),
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: None,
                workspace: None,
                timeout_secs: None,
                fail_on_unconfigured_provider: false,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(*profile),
                thinking,
                agent_role: None,
                orca_account: None,
                require_agent_login_even_in_dry_run: false,
                tools,
                tool_choice,
                parallel_tool_calls,
                managed_account_override: None,
                progress_tx: None,
                persistent_session: false,
                resume_session_id: None,
                resume_rules_preamble: None,
                resume_recalled_context: None,
            };
            let res = router.complete(&req);
            if let Some(ref jev) = attached_jev {
                orch.record_router_snapshot(jev);
            }
            if let Some(ref advice) = router.take_last_jev_route_advice() {
                orch.record_jev_route_advice_audit(Some("proxy"), advice);
            }
            let (r, _decision) = res.map_err(map_ai_err_to_proxy)?;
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
            let assembled = orch
                .assemble_prompt_with_jev_for_surface(
                    &bot,
                    &last_user_prompt,
                    &[],
                    &recall_hits,
                    None,
                    None,
                    &format!("proxy:bot:{slug}"),
                )
                .map_err(|e| {
                    let msg = redact_secrets(&e.to_string()).text;
                    if msg.contains("kg.db") || msg.contains("skill") {
                        (
                            503,
                            "Service Unavailable",
                            "api_error",
                            "skill_registry_unavailable",
                            msg,
                        )
                    } else {
                        (
                            500,
                            "Internal Server Error",
                            "api_error",
                            "internal_error",
                            msg,
                        )
                    }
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
                user_prompt: last_user_prompt.clone(),
                model: if use_router { None } else { bot.model.clone() },
                provider: bot_provider,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: resolved_profile_dir,
                workspace: Some(bot.workspace.clone()),
                timeout_secs: Some(timeout),
                fail_on_unconfigured_provider: true,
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
                tools,
                tool_choice,
                parallel_tool_calls,
                managed_account_override: bot.managed_account.clone(),
                progress_tx: None,
                persistent_session: false,
                resume_session_id: None,
                resume_rules_preamble: None,
                resume_recalled_context: None,
            };
            let mut resp = if use_router {
                let res = router.complete(&req);
                if let Some(ref jev) = attached_jev {
                    orch.record_router_snapshot(jev);
                }
                if let Some(ref advice) = router.take_last_jev_route_advice() {
                    orch.record_jev_route_advice_audit(Some(&bot.slug), advice);
                }
                res.map(|(r, _)| r).map_err(map_ai_err_to_proxy)?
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
                ai.complete(&req).map_err(map_ai_err_to_proxy)?
            };
            // S-M7: Run JEV Review on proxy bot: outputs too.
            match orch.jev_review_output_and_audit(
                Some(&bot.slug),
                &format!("proxy:bot:{slug}"),
                &last_user_prompt,
                &resp.text,
            ) {
                Ok((txt, rev_status)) => {
                    resp.text = txt;
                    if rev_status.is_some() {
                        resp.review_status = rev_status;
                    }
                }
                Err(e) => {
                    return Err((
                        422,
                        "Unprocessable Entity",
                        "invalid_request_error",
                        "jev_review_rejected",
                        redact_secrets(&e.to_string()).text,
                    ));
                }
            }
            resp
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
            if messages_have_images(&messages) && is_known_non_vision_model(model) {
                return Err((
                    422,
                    "Unprocessable Entity",
                    "invalid_request_error",
                    "unsupported_capability",
                    format!("model '{model}' is text-only and does not support image inputs"),
                ));
            }
            let req = ChatRequest {
                bot_slug: "proxy".to_string(),
                system_prompt,
                user_prompt: last_user_prompt.clone(),
                model: Some(model.clone()),
                provider: None,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: None,
                profile_dir: None,
                workspace: None,
                timeout_secs: None,
                fail_on_unconfigured_provider: false,
                messages: Some(messages),
                max_tokens,
                temperature,
                router_profile: Some(RouterProfile::Default),
                thinking,
                agent_role: None,
                orca_account: None,
                require_agent_login_even_in_dry_run: false,
                tools,
                tool_choice,
                parallel_tool_calls,
                managed_account_override: None,
                progress_tx: None,
                persistent_session: false,
                resume_session_id: None,
                resume_rules_preamble: None,
                resume_recalled_context: None,
            };
            router
                .complete_explicit_route(&route, &req)
                .map_err(map_ai_err_to_proxy)?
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
    const PATH: &str = "/v1/chat/completions";
    if body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !body_contains_image_hint(body) {
        return write_proxy_json(
            stream,
            413,
            "Payload Too Large",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
            &[],
        );
    }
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
    let (tools, tool_choice) = match parse_openai_tools(&parsed) {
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
    let image_data_bytes = sum_validated_image_data_bytes(&messages);
    if body.len().saturating_sub(image_data_bytes) > MAX_PROXY_REQUEST_BODY_BYTES as usize
        || (body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !messages_have_images(&messages))
    {
        return write_proxy_json(
            stream,
            413,
            "Payload Too Large",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
            &[],
        );
    }
    let parallel_tool_calls = parsed.get("parallel_tool_calls").and_then(Value::as_bool);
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
            tools,
            tool_choice,
            parallel_tool_calls,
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
    let openai_tool_calls: Vec<Value> = resp
        .tool_calls
        .iter()
        .map(|tc| {
            let args_s = match &tc.arguments {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            json!({
                "id": tc.id,
                "type": "function",
                "function": {
                    "name": tc.name,
                    "arguments": args_s,
                }
            })
        })
        .collect();
    let finish_reason = if !openai_tool_calls.is_empty() {
        "tool_calls"
    } else if resp.stop_reason.as_deref() == Some("length") {
        "length"
    } else {
        "stop"
    };

    if want_stream {
        let mut s = stream;
        write_sse_head(s, &jeo_headers)?;
        let mut delta = json!({ "role": "assistant", "content": resp.text });
        if !openai_tool_calls.is_empty() {
            delta["tool_calls"] = Value::Array(
                openai_tool_calls
                    .iter()
                    .enumerate()
                    .map(|(i, tc)| {
                        let mut c = tc.clone();
                        c["index"] = json!(i);
                        c
                    })
                    .collect(),
            );
        }
        let chunk_delta = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model_out,
            "choices": [{
                "index": 0,
                "delta": delta,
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
                "finish_reason": finish_reason,
            }]
        });
        write_sse_data(s, &chunk_done)?;
        s.write_all(b"data: [DONE]\n\n")?;
        s.flush()?;
        let _ = stream.shutdown(Shutdown::Write);
        return Ok(());
    }

    let (final_prompt_tokens, final_completion_tokens, final_total_tokens) =
        if let Some(ref u) = resp.usage {
            (u.input_tokens, u.output_tokens, u.total_tokens)
        } else {
            let tc_tokens: usize = resp
                .tool_calls
                .iter()
                .map(|tc| estimate_tokens(&tc.name) + estimate_tokens(&tc.arguments.to_string()))
                .sum();
            let comp = estimate_tokens(&resp.text).saturating_add(tc_tokens);
            (
                prompt_tokens as u64,
                comp as u64,
                prompt_tokens.saturating_add(comp) as u64,
            )
        };
    let mut msg_obj = json!({
        "role": "assistant",
        "content": if resp.text.is_empty() && !openai_tool_calls.is_empty() {
            Value::Null
        } else {
            Value::String(resp.text.clone())
        },
    });
    if !openai_tool_calls.is_empty() {
        msg_obj["tool_calls"] = Value::Array(openai_tool_calls);
    }
    let payload = json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model_out,
        "choices": [{
            "index": 0,
            "message": msg_obj,
            "finish_reason": finish_reason,
        }],
        "usage": {
            "prompt_tokens": final_prompt_tokens,
            "completion_tokens": final_completion_tokens,
            "total_tokens": final_total_tokens,
        },
    });
    write_proxy_json(stream, 200, "OK", &payload, &jeo_headers)
}

/// Host-side reusable OpenAI-compatible chat execution for `jeo-host` UDS `inference.chat`.
/// Reuses the exact body cap, tool/message validation, SSRF pinning, and secret redaction.
pub(crate) fn execute_openai_chat_json(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    body: &[u8],
) -> (u16, Value) {
    const PATH: &str = "/v1/chat/completions";
    if body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !body_contains_image_hint(body) {
        return (
            413,
            proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
        );
    }
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_json_body",
                    "invalid_json_body",
                ),
            );
        }
    };
    let (tools, tool_choice) = match parse_openai_tools(&parsed) {
        Ok(res) => res,
        Err(err) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    err.code,
                    &redact_secrets(&err.message).text,
                ),
            );
        }
    };
    let router_cfg = load_router_config_for_runtime(home, runtime);
    let model_raw = parsed["model"].as_str().unwrap_or("");
    let target = match parse_proxy_model_target(model_raw, router_cfg.as_ref()) {
        Ok(t) => t,
        Err(msg) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_model",
                    &redact_secrets(&msg).text,
                ),
            );
        }
    };
    let (system_parts, messages) = match parse_messages_array(parsed.get("messages"), true) {
        Ok(res) => res,
        Err(err) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    err.code,
                    &redact_secrets(&err.message).text,
                ),
            );
        }
    };
    let image_data_bytes = sum_validated_image_data_bytes(&messages);
    if body.len().saturating_sub(image_data_bytes) > MAX_PROXY_REQUEST_BODY_BYTES as usize
        || (body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !messages_have_images(&messages))
    {
        return (
            413,
            proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
        );
    }
    let parallel_tool_calls = parsed.get("parallel_tool_calls").and_then(Value::as_bool);
    let max_completion_tokens = match parse_optional_max_tokens(parsed.get("max_completion_tokens"))
    {
        Ok(v) => v,
        Err(msg) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
            );
        }
    };
    let max_tokens_raw = match parse_optional_max_tokens(parsed.get("max_tokens")) {
        Ok(v) => v,
        Err(msg) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
            );
        }
    };
    let max_tokens = max_completion_tokens.or(max_tokens_raw);
    let temperature = match parse_optional_temperature(parsed.get("temperature")) {
        Ok(v) => v,
        Err(msg) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
            );
        }
    };
    let thinking = match parse_optional_thinking(parsed.get("reasoning_effort")) {
        Ok(v) => v,
        Err(msg) => {
            return (
                400,
                proxy_error_payload(
                    PATH,
                    "invalid_request_error",
                    "invalid_request",
                    &redact_secrets(&msg).text,
                ),
            );
        }
    };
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
            thinking,
            tools,
            tool_choice,
            parallel_tool_calls,
        },
    ) {
        Ok(r) => r,
        Err((status, _reason, err_type, code, msg)) => {
            return (status, proxy_error_payload(PATH, err_type, code, &msg));
        }
    };
    let id = format!(
        "chatcmpl-{}",
        random_hex(6).unwrap_or_else(|_| "000000000000".to_string())
    );
    let created = unix_now_secs();
    let model_out = format!("{hdr_provider}/{hdr_model}");
    let openai_tool_calls: Vec<Value> = resp
        .tool_calls
        .iter()
        .map(|tc| {
            let args_s = match &tc.arguments {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            json!({
                "id": tc.id,
                "type": "function",
                "function": {
                    "name": tc.name,
                    "arguments": args_s,
                }
            })
        })
        .collect();
    let finish_reason = if !openai_tool_calls.is_empty() {
        "tool_calls"
    } else if resp.stop_reason.as_deref() == Some("length") {
        "length"
    } else {
        "stop"
    };
    let (final_prompt_tokens, final_completion_tokens, final_total_tokens) =
        if let Some(ref u) = resp.usage {
            (u.input_tokens, u.output_tokens, u.total_tokens)
        } else {
            let tc_tokens: usize = resp
                .tool_calls
                .iter()
                .map(|tc| estimate_tokens(&tc.name) + estimate_tokens(&tc.arguments.to_string()))
                .sum();
            let comp = estimate_tokens(&resp.text).saturating_add(tc_tokens);
            (
                prompt_tokens as u64,
                comp as u64,
                prompt_tokens.saturating_add(comp) as u64,
            )
        };
    let mut msg_obj = json!({
        "role": "assistant",
        "content": if resp.text.is_empty() && !openai_tool_calls.is_empty() {
            Value::Null
        } else {
            Value::String(resp.text.clone())
        },
    });
    if !openai_tool_calls.is_empty() {
        msg_obj["tool_calls"] = Value::Array(openai_tool_calls);
    }
    (
        200,
        json!({
            "id": id,
            "object": "chat.completion",
            "created": created,
            "model": model_out,
            "provider": hdr_provider,
            "fallbacks": hdr_fallbacks,
            "choices": [{
                "index": 0,
                "message": msg_obj,
                "finish_reason": finish_reason,
            }],
            "usage": {
                "prompt_tokens": final_prompt_tokens,
                "completion_tokens": final_completion_tokens,
                "total_tokens": final_total_tokens,
            },
        }),
    )
}

fn handle_anthropic_messages(
    home: &BotHome,
    runtime: &RuntimeIngressConfig,
    body: &[u8],
    stream: &TcpStream,
) -> Result<(), std::io::Error> {
    const PATH: &str = "/v1/messages";
    if body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !body_contains_image_hint(body) {
        return write_proxy_json(
            stream,
            413,
            "Payload Too Large",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
            &[],
        );
    }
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
    let (tools, tool_choice) = match parse_anthropic_tools(&parsed) {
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
    let image_data_bytes = sum_validated_image_data_bytes(&messages);
    if body.len().saturating_sub(image_data_bytes) > MAX_PROXY_REQUEST_BODY_BYTES as usize
        || (body.len() > MAX_PROXY_REQUEST_BODY_BYTES as usize && !messages_have_images(&messages))
    {
        return write_proxy_json(
            stream,
            413,
            "Payload Too Large",
            &proxy_error_payload(
                PATH,
                "invalid_request_error",
                "proxy_request_body_too_large",
                "proxy_request_body_too_large",
            ),
            &[],
        );
    }
    let parallel_tool_calls = parsed
        .get("tool_choice")
        .and_then(|tc| tc.get("disable_parallel_tool_use"))
        .and_then(Value::as_bool)
        .map(|disabled| !disabled);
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
            tools,
            tool_choice,
            parallel_tool_calls,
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

    let mut content_blocks = Vec::new();
    if !resp.text.is_empty() || resp.tool_calls.is_empty() {
        content_blocks.push(json!({ "type": "text", "text": resp.text }));
    }
    for tc in &resp.tool_calls {
        content_blocks.push(json!({
            "type": "tool_use",
            "id": tc.id,
            "name": tc.name,
            "input": tc.arguments,
        }));
    }
    let stop_reason = if !resp.tool_calls.is_empty() {
        "tool_use"
    } else if resp.stop_reason.as_deref() == Some("max_tokens") {
        "max_tokens"
    } else {
        "end_turn"
    };

    let (final_input_tokens, final_output_tokens) = if let Some(ref u) = resp.usage {
        (u.input_tokens, u.output_tokens)
    } else {
        let tc_tokens: usize = resp
            .tool_calls
            .iter()
            .map(|tc| estimate_tokens(&tc.name) + estimate_tokens(&tc.arguments.to_string()))
            .sum();
        (
            input_tokens as u64,
            estimate_tokens(&resp.text).saturating_add(tc_tokens) as u64,
        )
    };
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
                    "usage": { "input_tokens": final_input_tokens, "output_tokens": 0 },
                }
            }),
        )?;
        for (idx, blk) in content_blocks.iter().enumerate() {
            let btype = blk.get("type").and_then(Value::as_str).unwrap_or("text");
            if btype == "tool_use" {
                write_sse_event(
                    s,
                    "content_block_start",
                    &json!({
                        "type": "content_block_start",
                        "index": idx,
                        "content_block": {
                            "type": "tool_use",
                            "id": blk["id"],
                            "name": blk["name"],
                            "input": {},
                        },
                    }),
                )?;
                write_sse_event(
                    s,
                    "content_block_delta",
                    &json!({
                        "type": "content_block_delta",
                        "index": idx,
                        "delta": {
                            "type": "input_json_delta",
                            "partial_json": blk["input"].to_string(),
                        },
                    }),
                )?;
            } else {
                write_sse_event(
                    s,
                    "content_block_start",
                    &json!({
                        "type": "content_block_start",
                        "index": idx,
                        "content_block": { "type": "text", "text": "" },
                    }),
                )?;
                write_sse_event(
                    s,
                    "content_block_delta",
                    &json!({
                        "type": "content_block_delta",
                        "index": idx,
                        "delta": { "type": "text_delta", "text": blk["text"] },
                    }),
                )?;
            }
            write_sse_event(
                s,
                "content_block_stop",
                &json!({ "type": "content_block_stop", "index": idx }),
            )?;
        }
        write_sse_event(
            s,
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": { "stop_reason": stop_reason, "stop_sequence": Value::Null },
                "usage": { "output_tokens": final_output_tokens },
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
        "content": content_blocks,
        "stop_reason": stop_reason,
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": final_input_tokens,
            "output_tokens": final_output_tokens,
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
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut s = {
            let _io_read = jeo_bot_ai::test_http_spawn_rwlock()
                .read()
                .unwrap_or_else(|e| e.into_inner());
            TcpStream::connect_timeout(&addr, Duration::from_secs(3)).unwrap()
        };
        s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        s.set_write_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let bytes = req.as_bytes();
        let mut written = 0usize;
        while written < bytes.len() {
            let end = (written + 64 * 1024).min(bytes.len());
            let wres = {
                let _io_read = jeo_bot_ai::test_http_spawn_rwlock()
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                s.write(&bytes[written..end])
            };
            match wres {
                Ok(0) => break,
                Ok(n) => written += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if cfg!(target_os = "macos")
                        && e.raw_os_error() == Some(9)
                        && s.peer_addr().is_ok()
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(
                        deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .min(Duration::from_millis(5)),
                    );
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) && std::time::Instant::now() < deadline =>
                {
                    thread::yield_now();
                }
                Err(_) => break,
            }
        }
        let mut out_bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let rres = {
                let _io_read = jeo_bot_ai::test_http_spawn_rwlock()
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                s.read(&mut chunk)
            };
            match rres {
                Ok(0) => break,
                Ok(n) => out_bytes.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if cfg!(target_os = "macos")
                        && e.raw_os_error() == Some(9)
                        && s.peer_addr().is_ok()
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(
                        deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .min(Duration::from_millis(5)),
                    );
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) && std::time::Instant::now() < deadline =>
                {
                    thread::yield_now();
                }
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&out_bytes).into_owned()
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
                let mut stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                                    | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => return,
                    }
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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

        // 10. > 1 MiB plain-text body -> 413
        let big_plain_body = json!({
            "model": "router",
            "messages": [{ "role": "user", "content": "x".repeat(1_048_577) }]
        })
        .to_string();
        let r_big = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{big_plain_body}",
                big_plain_body.len()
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
    fn wave2_proxy_forwards_tools_and_png_image_and_rejects_text_only_with_422() {
        let openai_tool_resp = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "get_weather",
                            "arguments": "{\"city\":\"Seoul\"}"
                        }
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        })
        .to_string();
        let (u_ok, cap_ok, h_ok) = spawn_upstream(vec![
            (200, "OK", openai_tool_resp.clone()),
            (200, "OK", openai_tool_resp),
        ]);
        let routes = vec![
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "gpt-tools".into(),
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
            },
            ProviderRouteEntry {
                provider: "ollama".into(),
                model: "llama-text-only".into(),
                api_key_env: None,
                base_url: Some("http://127.0.0.1:11434".into()),
                cost_tier: CostTier::Free,
                max_context_tokens: 32_768,
                priority: 10,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Local],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
        ];
        let (base, home) = setup_proxy_env("wave2-tools-img", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            router_test_probes: Some((Some(false), Some(true))),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(3), runtime);
        });
        let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let post = |path: &str, body: Value| -> String {
            let s = body.to_string();
            send_http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nX-Jeo-Multimodal: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{s}",
                    s.len()
                ),
            )
        };
        let json_body = |raw: &str| -> Value {
            let b = raw.split_once("\r\n\r\n").unwrap().1;
            serde_json::from_str(b).unwrap()
        };

        // 1. OpenAI endpoint forwards tools + safe PNG data URL and returns tool_calls
        let r1 = post(
            "/v1/chat/completions",
            json!({
                "model": "openai/gpt-tools",
                "tools": [{"type": "function", "function": {"name": "get_weather", "parameters": {"type": "object"}}}],
                "tool_choice": "auto",
                "messages": [{"role": "user", "content": [
                    {"type": "text", "text": "describe"},
                    {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{png_b64}")}}
                ]}]
            }),
        );
        assert!(r1.starts_with("HTTP/1.1 200 OK"), "{r1}");
        let j1 = json_body(&r1);
        assert_eq!(j1["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            j1["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
            "get_weather"
        );

        // 2. Anthropic endpoint returns tool_use content block
        let r2 = post(
            "/v1/messages",
            json!({
                "model": "openai/gpt-tools",
                "tools": [{"name": "get_weather", "input_schema": {"type": "object"}}],
                "messages": [{"role": "user", "content": [
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png_b64}}
                ]}]
            }),
        );
        assert!(r2.starts_with("HTTP/1.1 200 OK"), "{r2}");
        let j2 = json_body(&r2);
        assert_eq!(j2["stop_reason"], "tool_use");
        assert_eq!(j2["content"][0]["type"], "tool_use");
        assert_eq!(j2["content"][0]["name"], "get_weather");

        // 3. Explicit text-only route returns HTTP 422 unsupported_capability (never drops tools)
        let r3 = post(
            "/v1/chat/completions",
            json!({
                "model": "ollama/llama-text-only",
                "tools": [{"type": "function", "function": {"name": "get_weather", "parameters": {"type": "object"}}}],
                "messages": [{"role": "user", "content": "hi"}]
            }),
        );
        assert!(r3.starts_with("HTTP/1.1 422 Unprocessable Entity"), "{r3}");
        assert_eq!(json_body(&r3)["error"]["code"], "unsupported_capability");

        let captured = cap_ok.lock().unwrap();
        assert_eq!(captured.len(), 2);
        assert!(
            captured[0].contains("get_weather") && captured[0].contains("data:image/png;base64,")
        );
        let _ = h_ok.join();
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
            let _ = serve_with_runtime(home, listener, token, 100, Some(14), runtime);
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

        // OpenAI rejects unsupported modalities (audio, file://, SSRF image URL, SVG data URL, malformed tool) with 400
        for bad in [
            json!({
                "model": "openai/ok",
                "functions": [{"name": "ls"}],
                "messages": [{"role": "user", "content": "hi"}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "http://169.254.169.254/latest/meta-data/"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "data:image/svg+xml;base64,PHN2Zy8+"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "input_audio", "input_audio": {"data": "AA=="}}]}]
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
        }

        // Anthropic rejects SSRF URL, SVG base64, audio block, and non-string system with 400
        for bad in [
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image", "source": {"type": "url", "url": "https://127.0.0.1.nip.io/x.png"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/svg+xml", "data": "PHN2Zy8+"}}]}]
            }),
            json!({
                "model": "openai/ok",
                "messages": [{"role": "user", "content": [{"type": "audio", "source": {"type": "base64"}}]}]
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

        // OpenAI 413 envelope (real > 1 MiB plain-text body)
        let big_plain_413 = json!({
            "model": "openai/ok",
            "messages": [{ "role": "user", "content": "y".repeat(1_048_577) }]
        })
        .to_string();
        let r_413 = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{big_plain_413}",
                big_plain_413.len()
            ),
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
            for _ in 0..crate::MAX_PROXY_CONNS {
                let mut s = loop {
                    match listener_up.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                                    | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => return,
                    }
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
                    let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
                    let mut drain = [0u8; 256];
                    while matches!(s.read(&mut drain), Ok(n) if n > 0) {}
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
        assert!(h_start.elapsed() < Duration::from_millis(500));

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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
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
            jeo_bot_ai::AgentBinaryOverrides::all_missing(
                bin_dir.join("missing-bin").to_string_lossy(),
            )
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
    fn sm12_and_n13_expect_100_continue_delayed_1_1mib_image_and_large_text_cap() {
        let openai_ok = json!({
            "choices": [{
                "message": { "role": "assistant", "content": "img-ok" },
                "finish_reason": "stop"
            }]
        })
        .to_string();
        let (u_ok, _cap, h_ok) =
            spawn_upstream(vec![(200, "OK", openai_ok.clone()), (200, "OK", openai_ok)]);
        let routes = vec![ProviderRouteEntry {
            provider: "openai".into(),
            model: "gpt-vision".into(),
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
        let (base, home) = setup_proxy_env("sm12-n13", routes);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(PROXY_TOKEN.into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            trust_proxy_loopback: false,
            public_origins: Vec::new(),
            enable_ui: false,
            dry_run: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let mut test_env = BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "upstream-key".into());
        let runtime = RuntimeIngressConfig {
            router_test_loopback: true,
            router_test_env: Some(test_env),
            ..Default::default()
        };
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(4), runtime);
        });

        let encode_b64 = |bytes: &[u8]| -> String {
            const TBL: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
            for chunk in bytes.chunks(3) {
                let b0 = chunk[0] as usize;
                let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
                let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
                out.push(TBL[b0 >> 2] as char);
                out.push(TBL[((b0 & 3) << 4) | (b1 >> 4)] as char);
                if chunk.len() > 1 {
                    out.push(TBL[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
                } else {
                    out.push('=');
                }
                if chunk.len() > 2 {
                    out.push(TBL[b2 & 0x3f] as char);
                } else {
                    out.push('=');
                }
            }
            out
        };

        // Build ~1.1 MiB valid base64 PNG body
        let raw_png = vec![0x89u8; 850 * 1024];
        let b64_png = encode_b64(&raw_png);
        let img_body = json!({
            "model": "openai/gpt-vision",
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "describe" },
                    { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{b64_png}") } }
                ]
            }]
        })
        .to_string();
        assert!(img_body.len() > 1_048_576);

        // 1) Unauthenticated Expect: 100-continue must get 401 WITHOUT 100 Continue
        let r_unauth = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                img_body.len()
            ),
        );
        assert!(
            r_unauth.starts_with("HTTP/1.1 401 Unauthorized") && !r_unauth.contains("100 Continue"),
            "{r_unauth}"
        );

        // 2) Authenticated Expect: 100-continue receives 100 Continue then 200 OK
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let hdr = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nExpect: 100-continue\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            img_body.len()
        );
        s.write_all(hdr.as_bytes()).unwrap();
        s.flush().unwrap();
        let mut cont = [0u8; 25];
        s.read_exact(&mut cont).unwrap();
        assert_eq!(&cont, b"HTTP/1.1 100 Continue\r\n\r\n");
        s.write_all(img_body.as_bytes()).unwrap();
        s.flush().unwrap();
        let mut resp_100 = String::new();
        s.read_to_string(&mut resp_100).unwrap();
        assert!(resp_100.starts_with("HTTP/1.1 200 OK"), "{resp_100}");
        assert!(resp_100.contains("img-ok"), "{resp_100}");

        // 3) 0.4s delayed 1.1 MiB image upload without Expect header returns 200 OK
        let mut s2 = std::net::TcpStream::connect(addr).unwrap();
        s2.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let hdr2 = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            img_body.len()
        );
        s2.write_all(hdr2.as_bytes()).unwrap();
        s2.flush().unwrap();
        thread::sleep(Duration::from_millis(400));
        s2.write_all(img_body.as_bytes()).unwrap();
        s2.flush().unwrap();
        let mut resp_delay = String::new();
        s2.read_to_string(&mut resp_delay).unwrap();
        assert!(resp_delay.starts_with("HTTP/1.1 200 OK"), "{resp_delay}");

        // 4) N13: 1 tiny PNG + 2 MiB text rejected with 413
        let tiny_png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let big_text_body = json!({
            "model": "openai/gpt-vision",
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "t".repeat(2 * 1024 * 1024) },
                    { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{tiny_png}") } }
                ]
            }]
        })
        .to_string();
        let r_big_text = send_http(
            addr,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {PROXY_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{big_text_body}",
                big_text_body.len()
            ),
        );
        assert!(
            r_big_text.starts_with("HTTP/1.1 413 Payload Too Large"),
            "{r_big_text}"
        );

        let _ = srv.join();
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&base);
    }
}
