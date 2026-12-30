#![forbid(unsafe_code)]

//! Generic Agent Client Protocol (ACP) adapter covering Orca's 11 ACP coding/chat agents:
//! `grok`, `cursor`, `copilot`, `kimi`, `kiro`, `goose`, `hermes`, `qwen-code`, `cline`,
//! `droid`, and `devin`.
//!
//! Security invariants:
//! - Declarative dialect specs — zero `/bin/sh -c` or shell interpolation.
//! - Scrubbed child environments via `build_cli_agent_env_with_profile`.
//! - Private `0600` temp prompt files when passing system instructions on disk.
//! - POSIX PGID timeout + clean kill via `run_cli_bounded`.
//! - Secret redaction and ANSI/BiDi stripping on all captured output/errors.

use crate::cli_agents::{
    build_cli_agent_env_with_profile, compose_cli_prompt, probe_agent_models, probe_version,
    sanitize_output, unavailable_probe, validate_optional_model, AgentProbeResult, CliAgentAdapter,
    CliCodingOutput, CliCodingRequest, ProbeTempDir, AGENT_PROBE_TIMEOUT_SECS,
};
use crate::{
    classify_cooldown_trigger_error, is_retryable_cli_error_raw, run_cli_bounded,
    run_cli_bounded_with_context, AiError, ChatRequest, ChatResponse, PrivatePromptFile,
    ProviderKind, DEFAULT_CLI_TIMEOUT_SECS, MAX_CLI_TIMEOUT_SECS,
};
use jeo_bot_policy::validate_agent_model_id;
use jeo_bot_types::{
    AgentModelInfo, AgentRole, AgentSessionCapabilities, AuthSource, CliAgentKind, ForkMode,
    ModelSource, SteeringMode, ThinkingLevel,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcpTransport {
    JsonRpcStdio,
    CliFlag,
}

impl AcpTransport {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::JsonRpcStdio => "jsonrpc_stdio",
            Self::CliFlag => "cli_flag",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AcpDialectSpec {
    pub kind: CliAgentKind,
    pub binary_name: &'static str,
    pub transport: AcpTransport,
    pub acp_args: &'static [&'static str],
    pub chat_args: &'static [&'static str],
    pub coding_args: &'static [&'static str],
    pub auth_status_args: &'static [&'static str],
    pub models_args: &'static [&'static str],
    pub login_args: &'static [&'static str],
    pub logout_args: &'static [&'static str],
    pub model_flag: Option<&'static str>,
    pub prompt_file_flag: Option<&'static str>,
    pub supports_chat: bool,
    pub default_model: &'static str,
    pub catalog: &'static [(&'static str, &'static str, bool)],
}

const GROK_CATALOG: &[(&str, &str, bool)] = &[
    ("grok-4", "Grok 4", true),
    ("grok-3-mini", "Grok 3 Mini", true),
];
const CURSOR_CATALOG: &[(&str, &str, bool)] = &[
    ("auto", "Cursor Auto", true),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6 (Cursor)", true),
];
const COPILOT_CATALOG: &[(&str, &str, bool)] = &[
    ("gpt-5", "GPT-5 (Copilot)", true),
    ("claude-sonnet-4.6", "Claude Sonnet 4.6 (Copilot)", true),
];
const KIMI_CATALOG: &[(&str, &str, bool)] = &[
    ("kimi-k2", "Kimi K2", true),
    ("kimi-k2-thinking", "Kimi K2 Thinking", true),
];
const KIRO_CATALOG: &[(&str, &str, bool)] = &[
    ("claude-sonnet-4-6", "Claude Sonnet 4.6 (Kiro)", true),
    ("auto", "Kiro Auto", false),
];
const GOOSE_CATALOG: &[(&str, &str, bool)] = &[("default", "Goose Configured Default", true)];
const HERMES_CATALOG: &[(&str, &str, bool)] = &[("default", "Hermes Default", false)];
const QWEN_CATALOG: &[(&str, &str, bool)] = &[
    ("qwen3-coder-plus", "Qwen3 Coder Plus", true),
    ("qwen3-coder-flash", "Qwen3 Coder Flash", false),
];
const CLINE_CATALOG: &[(&str, &str, bool)] = &[("default", "Cline Default", true)];
const DROID_CATALOG: &[(&str, &str, bool)] = &[("default", "Factory Droid Default", true)];
const DEVIN_CATALOG: &[(&str, &str, bool)] = &[("devin-default", "Devin Default", true)];

pub const ACP_DIALECT_CATALOG: [AcpDialectSpec; 11] = [
    AcpDialectSpec {
        kind: CliAgentKind::Grok,
        binary_name: "grok",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "grok-4",
        catalog: GROK_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Cursor,
        binary_name: "cursor-agent",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &["status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "auto",
        catalog: CURSOR_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Copilot,
        binary_name: "copilot",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["--acp"],
        chat_args: &["--acp"],
        coding_args: &["--acp"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["auth", "login"],
        logout_args: &["auth", "logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "gpt-5",
        catalog: COPILOT_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Kimi,
        binary_name: "kimi",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &[],
        models_args: &[],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "kimi-k2",
        catalog: KIMI_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Kiro,
        binary_name: "kiro",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["auth", "login"],
        logout_args: &["auth", "logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "claude-sonnet-4-6",
        catalog: KIRO_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Goose,
        binary_name: "goose",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &["info"],
        models_args: &["models"],
        login_args: &["configure"],
        logout_args: &[],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "default",
        catalog: GOOSE_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Hermes,
        binary_name: "hermes",
        transport: AcpTransport::CliFlag,
        acp_args: &[],
        chat_args: &["run", "--json", "--read-only"],
        coding_args: &["run", "--json"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: Some("--system-prompt-file"),
        supports_chat: true,
        default_model: "default",
        catalog: HERMES_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::QwenCode,
        binary_name: "qwen",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["--experimental-acp"],
        chat_args: &["--experimental-acp"],
        coding_args: &["--experimental-acp"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "qwen3-coder-plus",
        catalog: QWEN_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Cline,
        binary_name: "cline",
        transport: AcpTransport::CliFlag,
        acp_args: &[],
        chat_args: &["run", "--json", "--read-only"],
        coding_args: &["run", "--json"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["auth"],
        logout_args: &["auth", "logout"],
        model_flag: Some("--model"),
        prompt_file_flag: Some("--system-prompt-file"),
        supports_chat: true,
        default_model: "default",
        catalog: CLINE_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Droid,
        binary_name: "droid",
        transport: AcpTransport::CliFlag,
        acp_args: &[],
        chat_args: &["exec", "--output-format", "json"],
        coding_args: &["exec", "--output-format", "json"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: Some("--system-prompt-file"),
        supports_chat: true,
        default_model: "default",
        catalog: DROID_CATALOG,
    },
    AcpDialectSpec {
        kind: CliAgentKind::Devin,
        binary_name: "devin",
        transport: AcpTransport::JsonRpcStdio,
        acp_args: &["acp"],
        chat_args: &["acp"],
        coding_args: &["acp"],
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
        login_args: &["login"],
        logout_args: &["logout"],
        model_flag: Some("--model"),
        prompt_file_flag: None,
        supports_chat: true,
        default_model: "devin-default",
        catalog: DEVIN_CATALOG,
    },
];

pub fn acp_spec_for(kind: CliAgentKind) -> Option<&'static AcpDialectSpec> {
    ACP_DIALECT_CATALOG.iter().find(|s| s.kind == kind)
}

/// Build newline-delimited JSON-RPC 2.0 ACP request framing sent on stdin.
pub fn build_acp_jsonrpc_stdin(
    agent: CliAgentKind,
    model: Option<&str>,
    cwd: Option<&Path>,
    prompt: &str,
) -> Vec<u8> {
    let cwd_str = cwd
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": { "name": "jeo-bot", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let mut new_params = json!({
        "cwd": cwd_str,
        "mcpServers": [],
    });
    if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
        new_params["model"] = Value::String(m.to_string());
    }
    let session_new = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "session/new",
        "params": new_params
    });
    let session_prompt = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "session/prompt",
        "params": {
            "agent": agent.as_str(),
            "prompt": [{ "type": "text", "text": prompt }]
        }
    });
    format!("{init}\n{session_new}\n{session_prompt}\n").into_bytes()
}

const MAX_ACP_PARSE_LINE_BYTES: usize = 5 * 1024 * 1024;
const MAX_ACP_HARD_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ACP_DISCARD_PREFIX_BYTES: usize = 64 * 1024;
const MAX_ACP_ANSWER_BYTES: usize = 4 * 1024 * 1024;
const MAX_ACP_STDERR_BYTES: usize = 65_536;
const MAX_ACP_ERROR_SNIPPET_CHARS: usize = 2048;

const DISCARDABLE_ACP_SESSION_UPDATES: &[&str] = &[
    "agent_thought_chunk",
    "tool_call",
    "tool_call_update",
    "plan",
    "available_commands_update",
    "current_mode_update",
];

fn scan_json_string(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            let esc = *bytes.get(i)?;
            match esc {
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                b'/' => out.push(b'/'),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0c),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'u' => {
                    let hex_end = i.checked_add(5)?;
                    let hex_slice = bytes.get(i + 1..hex_end)?;
                    let hex_str = std::str::from_utf8(hex_slice).ok()?;
                    let code = u32::from_str_radix(hex_str, 16).ok()?;
                    if let Some(ch) = char::from_u32(code) {
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    i += 4;
                }
                other => out.push(other),
            }
            i += 1;
        } else if b == b'"' {
            return Some((String::from_utf8_lossy(&out).into_owned(), i + 1));
        } else {
            out.push(b);
            i += 1;
        }
    }
    None
}

fn skip_json_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// String-aware JSON prefix inspector for oversized ACP lines (`5 MiB..=8 MiB`, Q4).
/// Fails closed: returns `true` ONLY when the buffered prefix proves the line is a known
/// non-critical `session/update` notification with no top-level `id`/`result`/`error`
/// and no `agent_message_chunk` or `session/request_permission`.
fn is_safe_discardable_acp_prefix(prefix: &[u8]) -> bool {
    let mut i = skip_json_ws(prefix, 0);
    if prefix.get(i) != Some(&b'{') {
        return false;
    }
    let mut stack: Vec<u8> = Vec::new();
    let mut expect_key: Vec<bool> = Vec::new();
    let mut pending_key: Vec<Option<String>> = Vec::new();
    let mut has_top_level_id = false;
    let mut has_top_level_result = false;
    let mut has_top_level_error = false;
    let mut top_level_method: Option<String> = None;
    let mut session_update_kind: Option<String> = None;
    let mut saw_forbidden = false;

    while i < prefix.len() {
        i = skip_json_ws(prefix, i);
        if i >= prefix.len() {
            break;
        }
        let b = prefix[i];
        match b {
            b'{' => {
                stack.push(b'{');
                expect_key.push(true);
                pending_key.push(None);
                i += 1;
            }
            b'[' => {
                stack.push(b'[');
                expect_key.push(false);
                pending_key.push(None);
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                expect_key.pop();
                pending_key.pop();
                if let Some(pk) = pending_key.last_mut() {
                    *pk = None;
                }
                i += 1;
                if stack.is_empty() {
                    break;
                }
            }
            b',' => {
                if stack.last() == Some(&b'{') {
                    if let Some(ek) = expect_key.last_mut() {
                        *ek = true;
                    }
                    if let Some(pk) = pending_key.last_mut() {
                        *pk = None;
                    }
                }
                i += 1;
            }
            b':' => {
                if let Some(ek) = expect_key.last_mut() {
                    *ek = false;
                }
                i += 1;
            }
            b'"' => {
                let Some((s, next_i)) = scan_json_string(prefix, i) else {
                    break;
                };
                i = next_i;
                if stack.last() == Some(&b'{') && expect_key.last() == Some(&true) {
                    if stack.len() == 1 {
                        match s.as_str() {
                            "id" => has_top_level_id = true,
                            "result" => has_top_level_result = true,
                            "error" => has_top_level_error = true,
                            _ => {}
                        }
                    }
                    if let Some(pk) = pending_key.last_mut() {
                        *pk = Some(s);
                    }
                } else {
                    let key_here = pending_key.last().and_then(|o| o.as_deref());
                    if stack.len() == 1 && key_here == Some("method") {
                        if s == "session/request_permission" {
                            saw_forbidden = true;
                        }
                        top_level_method = Some(s);
                    } else if (2..=3).contains(&stack.len())
                        && matches!(key_here, Some("sessionUpdate") | Some("session_update"))
                    {
                        if s == "agent_message_chunk" || s == "session/request_permission" {
                            saw_forbidden = true;
                        }
                        if session_update_kind.is_none() {
                            session_update_kind = Some(s);
                        }
                    }
                    if let Some(pk) = pending_key.last_mut() {
                        *pk = None;
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    !has_top_level_id
        && !has_top_level_result
        && !has_top_level_error
        && !saw_forbidden
        && top_level_method.as_deref() == Some("session/update")
        && session_update_kind
            .as_deref()
            .is_some_and(|k| DISCARDABLE_ACP_SESSION_UPDATES.contains(&k))
}

fn extract_agent_message_chunk<'a>(
    val: &'a Value,
    expected_session_id: Option<&str>,
) -> Option<&'a str> {
    if val.get("method").and_then(Value::as_str) != Some("session/update") {
        return None;
    }
    let params = val.get("params")?;
    if let Some(expected) = expected_session_id {
        let msg_sid = params
            .get("sessionId")
            .or_else(|| params.get("session_id"))
            .and_then(Value::as_str)?;
        if msg_sid != expected {
            return None;
        }
    }
    let update = params.get("update")?;
    let kind = update
        .get("sessionUpdate")
        .or_else(|| update.get("session_update"))
        .and_then(Value::as_str)?;
    if kind != "agent_message_chunk" {
        return None;
    }
    update
        .get("content")
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
}

fn toml_has_nonempty_secret_key(raw: &str) -> bool {
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let kl = k.trim().to_ascii_lowercase();
        if matches!(
            kl.as_str(),
            "api_key" | "access_token" | "oauth_token" | "refresh_token" | "auth_token" | "token"
        ) {
            let val = v.trim().trim_matches('"').trim_matches('\'').trim();
            if !val.is_empty() {
                return true;
            }
        }
    }
    false
}

fn json_has_nonempty_auth_field(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.iter().any(|(k, v)| {
        let kl = k.to_ascii_lowercase();
        let is_auth_key = kl.contains("token")
            || kl.contains("api_key")
            || kl.contains("apikey")
            || kl.contains("secret")
            || kl.contains("oauth")
            || kl.contains("session");
        is_auth_key && v.as_str().is_some_and(|s| !s.trim().is_empty())
    })
}

/// Detect real local credentials/tokens for ACP agents without an `auth status` subcommand (N9).
/// On a clean isolated home without env keys or non-empty token files, returns `(false, None, hint)`.
fn detect_local_acp_auth(
    kind: CliAgentKind,
    env: &BTreeMap<String, String>,
    profile_dir: Option<&Path>,
) -> (bool, Option<String>, Option<&'static str>) {
    let env_keys: &[&str] = match kind {
        CliAgentKind::Kimi => &["KIMI_API_KEY", "MOONSHOT_API_KEY"],
        CliAgentKind::Grok => &["XAI_API_KEY"],
        CliAgentKind::QwenCode => &["DASHSCOPE_API_KEY", "QWEN_API_KEY"],
        _ => &[],
    };
    for key in env_keys {
        if env.get(*key).is_some_and(|v| !v.trim().is_empty()) {
            return (
                true,
                Some(format!("env:{key}")),
                Some("local API key env configured"),
            );
        }
    }
    let kimi_home_dir = if kind == CliAgentKind::Kimi {
        profile_dir
            .map(Path::to_path_buf)
            .or_else(|| {
                env.get("KIMI_CODE_HOME")
                    .filter(|v| !v.trim().is_empty())
                    .map(std::path::PathBuf::from)
            })
            .or_else(|| {
                env.get("HOME")
                    .map(|h| std::path::PathBuf::from(h).join(".kimi-code"))
            })
    } else {
        None
    };
    if let Some(home) = kimi_home_dir {
        let candidates: &[&str] = &[
            "credentials/kimi-code.json",
            "credentials.json",
            "config.toml",
        ];
        for rel in candidates {
            let p = home.join(rel);
            let Ok(raw) = std::fs::read_to_string(&p) else {
                continue;
            };
            let has_cred = if rel.ends_with(".toml") {
                toml_has_nonempty_secret_key(&raw)
            } else {
                json_has_nonempty_auth_field(&raw)
            };
            if has_cred {
                return (
                    true,
                    Some("acp:local_credentials".to_string()),
                    Some("local credential file detected"),
                );
            }
        }
    }
    if kind == CliAgentKind::Kimi {
        (false, None, Some("not authenticated (run `kimi login`)"))
    } else {
        (false, None, None)
    }
}

/// Extract text and optional served model from ACP JSON-RPC 2.0 / NDJSON output,
/// falling back to sanitized plain stdout when the output contains no JSON-RPC frames.
pub fn parse_acp_output(stdout: &str, fallback_model: &str) -> (String, String, bool) {
    let mut chunks = Vec::new();
    let mut result_text: Option<String> = None;
    let mut served_model: Option<String> = None;
    let mut saw_json = false;
    let mut saw_error: Option<String> = None;

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        saw_json = true;
        if let Some(err) = val.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string());
            saw_error = Some(msg);
        }
        if let Some(m) = val
            .get("result")
            .and_then(|r| r.get("model"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            served_model = Some(m.trim().to_string());
        }
        // ACP session/update streaming text chunks (N1: strict agent_message_chunk filter)
        if let Some(txt) = extract_agent_message_chunk(&val, None) {
            chunks.push(txt.to_string());
        }
        // Final JSON-RPC result text
        if let Some(res) = val.get("result") {
            if let Some(txt) = res
                .get("text")
                .or_else(|| res.get("output"))
                .or_else(|| res.get("result"))
                .or_else(|| res.get("content"))
                .and_then(Value::as_str)
            {
                if !txt.trim().is_empty() {
                    result_text = Some(txt.to_string());
                }
            } else if let Some(arr) = res.get("content").and_then(Value::as_array) {
                let mut parts = Vec::new();
                for item in arr {
                    if let Some(t) = item.get("text").and_then(Value::as_str) {
                        parts.push(t);
                    }
                }
                if !parts.is_empty() {
                    result_text = Some(parts.join(""));
                }
            }
        }
        // Generic CLI flag JSON result
        if result_text.is_none() {
            for k in ["response", "result", "text", "message"] {
                if let Some(s) = val.get(k).and_then(Value::as_str) {
                    if !s.trim().is_empty() {
                        result_text = Some(s.to_string());
                        break;
                    }
                }
            }
        }
    }

    if let Some(err_msg) = saw_error {
        return (
            sanitize_output(&err_msg),
            served_model.unwrap_or_else(|| fallback_model.to_string()),
            true,
        );
    }
    if !chunks.is_empty() {
        return (
            sanitize_output(&chunks.join("")),
            served_model.unwrap_or_else(|| fallback_model.to_string()),
            false,
        );
    }
    if let Some(txt) = result_text {
        return (
            sanitize_output(&txt),
            served_model.unwrap_or_else(|| fallback_model.to_string()),
            false,
        );
    }
    if saw_json {
        return (
            String::new(),
            served_model.unwrap_or_else(|| fallback_model.to_string()),
            false,
        );
    }
    (
        sanitize_output(stdout),
        served_model.unwrap_or_else(|| fallback_model.to_string()),
        false,
    )
}

fn is_not_authenticated_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("not logged in")
        || lower.contains("not signed in")
        || lower.contains("not authenticated")
        || lower.contains("authentication required")
        || lower.contains("login required")
        || lower.contains("please sign in")
        || lower.contains("unauthenticated")
        || lower.contains("unauthorized")
}

struct AcpChildGuard {
    child: Child,
    _sb_temp: Option<jeo_bot_store::SandboxTempDirGuard>,
}

impl Drop for AcpChildGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let pgid = self.child.id();
            let _ = crate::signal_process_group(pgid, "TERM");
            for _ in 0..10 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(15));
            }
            // N4: Always SIGKILL the entire process group even if the leader already exited
            // on SIGTERM, so TERM-trapping grandchildren cannot survive.
            let _ = crate::signal_process_group(pgid, "KILL");
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_acp_child(
    provider: &'static str,
    bin: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
    home_override: Option<&Path>,
) -> Result<AcpChildGuard, AiError> {
    let jeo_home = home_override
        .map(Path::to_path_buf)
        .or_else(|| {
            env.get("JEO_BOT_HOME")
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from)
        })
        .unwrap_or_else(jeo_bot_store::BotHome::resolve_default);
    let bot_hint = bot_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env.get("JEO_BOT_TURN_SLUG").map(String::as_str));
    let space_hint = space_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env.get("JEO_BOT_SPACE").map(String::as_str));
    let ws = cwd
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(std::env::temp_dir);
    let space_sb = jeo_bot_store::resolve_sandbox_mode_for_workspace(
        &jeo_home,
        &[ws.as_path()],
        bot_hint,
        space_hint,
    )
    .map_err(|e| AiError::Cli {
        provider,
        message: e.to_string(),
        retryable: false,
    })?;
    // M-5: ACP agents default to `Allow` egress when `JEO_BOT_SANDBOX_EGRESS` is unset
    // (still enforcing OS file/secret isolation and honoring explicit env overrides).
    let (sb_mode, sb_egress) = jeo_bot_store::resolve_effective_sandbox_config_with_default_egress(
        space_sb,
        jeo_bot_types::SandboxEgressPolicy::Allow,
    )
    .map_err(|e| AiError::Cli {
        provider,
        message: e.to_string(),
        retryable: false,
    })?;
    let prepared = jeo_bot_store::prepare_sandboxed_command(
        sb_mode,
        sb_egress,
        &ws,
        &jeo_home,
        &[],
        &[],
        bin,
        args,
        env,
    )
    .map_err(|e| AiError::Cli {
        provider,
        message: e.to_string(),
        retryable: false,
    })?;
    let mut cmd = Command::new(&prepared.program);
    cmd.args(&prepared.args)
        .env_clear()
        .envs(&prepared.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = {
        let _guard = crate::spawn_lock();
        cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AiError::NotInstalled {
                    provider,
                    message: format!("binary '{bin}' not found: {e}"),
                }
            } else {
                AiError::Cli {
                    provider,
                    message: format!("failed to spawn '{bin}': {e}"),
                    retryable: false,
                }
            }
        })?
    };
    Ok(AcpChildGuard {
        child,
        _sb_temp: Some(prepared.temp_dir_guard),
    })
}

struct BoundedStdinWriter {
    tx: mpsc::SyncSender<(Vec<u8>, mpsc::SyncSender<std::io::Result<()>>)>,
}

impl BoundedStdinWriter {
    fn spawn(mut stdin: std::process::ChildStdin) -> Self {
        let (tx, rx) = mpsc::sync_channel::<(Vec<u8>, mpsc::SyncSender<std::io::Result<()>>)>(16);
        thread::spawn(move || {
            while let Ok((bytes, reply_tx)) = rx.recv() {
                let res = stdin.write_all(&bytes).and_then(|()| stdin.flush());
                let is_err = res.is_err();
                let _ = reply_tx.send(res);
                if is_err {
                    break;
                }
            }
        });
        Self { tx }
    }

    fn write_jsonrpc_bounded(
        &self,
        val: &Value,
        deadline: Instant,
        provider: &'static str,
        timeout_secs: u64,
    ) -> Result<(), AiError> {
        let mut line = serde_json::to_string(val).map_err(|e| AiError::Cli {
            provider,
            message: format!("ACP JSON-RPC encode failed: {e}"),
            retryable: false,
        })?;
        line.push('\n');
        let bytes = line.into_bytes();
        let (reply_tx, reply_rx) = mpsc::sync_channel::<std::io::Result<()>>(1);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AiError::Timeout {
                provider,
                timeout_secs,
            });
        }
        match self.tx.try_send((bytes, reply_tx)) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => {
                return Err(AiError::Timeout {
                    provider,
                    timeout_secs,
                });
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                return Err(AiError::Cli {
                    provider,
                    message: "ACP stdin writer closed unexpectedly".to_string(),
                    retryable: false,
                });
            }
        }
        match reply_rx.recv_timeout(remaining) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(AiError::Cli {
                provider,
                message: format!("ACP stdin write failed: {e}"),
                retryable: false,
            }),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(AiError::Timeout {
                provider,
                timeout_secs,
            }),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(AiError::Cli {
                provider,
                message: "ACP stdin writer disconnected".to_string(),
                retryable: false,
            }),
        }
    }
}

fn read_bounded_acp_line(
    reader: &mut BufReader<std::process::ChildStdout>,
    max_parse_line: usize,
    max_hard_line: usize,
) -> Result<Option<String>, String> {
    use std::io::BufRead;
    let mut line = Vec::new();
    let mut seen_bytes = 0usize;
    let mut discarding = false;
    loop {
        let buf = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("ACP stdout read error: {e}")),
        };
        if buf.is_empty() {
            if seen_bytes == 0 {
                return Ok(None);
            }
            break;
        }
        if let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
            let take = nl_pos + 1;
            seen_bytes = seen_bytes.saturating_add(nl_pos);
            if seen_bytes > max_hard_line {
                reader.consume(take);
                return Err(format!(
                    "ACP stdout line exceeded {max_hard_line} byte limit"
                ));
            }
            if !discarding {
                if line.len().saturating_add(nl_pos) > max_parse_line {
                    let keep = MAX_ACP_DISCARD_PREFIX_BYTES.saturating_sub(line.len());
                    if keep > 0 {
                        line.extend_from_slice(&buf[..nl_pos.min(keep)]);
                    }
                    line.truncate(MAX_ACP_DISCARD_PREFIX_BYTES);
                    line.shrink_to_fit();
                    discarding = true;
                } else {
                    line.extend_from_slice(&buf[..nl_pos]);
                }
            }
            reader.consume(take);
            break;
        } else {
            let avail = buf.len();
            seen_bytes = seen_bytes.saturating_add(avail);
            if seen_bytes > max_hard_line {
                reader.consume(avail);
                return Err(format!(
                    "ACP stdout line exceeded {max_hard_line} byte limit"
                ));
            }
            if !discarding {
                if line.len().saturating_add(avail) > max_parse_line {
                    let keep = MAX_ACP_DISCARD_PREFIX_BYTES.saturating_sub(line.len());
                    if keep > 0 {
                        line.extend_from_slice(&buf[..avail.min(keep)]);
                    }
                    line.truncate(MAX_ACP_DISCARD_PREFIX_BYTES);
                    line.shrink_to_fit();
                    discarding = true;
                } else {
                    line.extend_from_slice(buf);
                }
            }
            reader.consume(avail);
        }
    }
    if discarding {
        if is_safe_discardable_acp_prefix(&line) {
            return Ok(Some(String::new()));
        }
        return Err(format!(
            "ACP critical or unverified message line exceeded {max_parse_line} byte parse limit ({seen_bytes} bytes)"
        ));
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

fn spawn_bounded_stdout_reader(
    stdout: std::process::ChildStdout,
) -> mpsc::Receiver<Result<Option<String>, String>> {
    let (tx, rx) = mpsc::sync_channel::<Result<Option<String>, String>>(256);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            match read_bounded_acp_line(
                &mut reader,
                MAX_ACP_PARSE_LINE_BYTES,
                MAX_ACP_HARD_LINE_BYTES,
            ) {
                Ok(Some(line)) => {
                    if line.is_empty() {
                        continue;
                    }
                    if tx.send(Ok(Some(line))).is_err() {
                        break;
                    }
                }
                Ok(None) => {
                    let _ = tx.send(Ok(None));
                    break;
                }
                Err(msg) => {
                    let _ = tx.send(Err(msg));
                    break;
                }
            }
        }
    });
    rx
}

/// Continuously drain stderr to EOF so verbose agents never receive SIGPIPE,
/// while retaining only the first `MAX_ACP_STDERR_BYTES` bytes (N6).
/// Reports completion over a bounded channel so callers never block in `.join()` (N2).
fn spawn_bounded_stderr_reader(
    stderr_opt: Option<std::process::ChildStderr>,
) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stderr_opt {
            use std::io::Read;
            let mut tmp = [0u8; 4096];
            loop {
                match s.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        let remain = MAX_ACP_STDERR_BYTES.saturating_sub(buf.len());
                        if remain > 0 {
                            buf.extend_from_slice(&tmp[..n.min(remain)]);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
        let _ = tx.send(buf);
    });
    rx
}

fn collect_stderr_bounded(rx: &mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
    rx.recv_timeout(Duration::from_millis(100))
        .unwrap_or_default()
}

fn recv_jsonrpc_value(
    rx: &mpsc::Receiver<Result<Option<String>, String>>,
    deadline: Instant,
    provider: &'static str,
    timeout_secs: u64,
) -> Result<Option<Value>, AiError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AiError::Timeout {
                provider,
                timeout_secs,
            });
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(Some(line))) => {
                let trimmed = line.trim();
                if !trimmed.starts_with('{') {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                    return Ok(Some(val));
                }
            }
            Ok(Ok(None)) => return Ok(None),
            Ok(Err(overflow_msg)) => {
                return Err(AiError::Cli {
                    provider,
                    message: overflow_msg,
                    retryable: false,
                });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(AiError::Timeout {
                    provider,
                    timeout_secs,
                });
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
        }
    }
}

fn capability_flag_present(obj: &Value, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(b) = v.as_bool() {
                return Some(b);
            }
            if v.is_object() {
                return Some(true);
            }
        }
    }
    None
}

fn parse_acp_capabilities(kind: CliAgentKind, init_result: &Value) -> AgentSessionCapabilities {
    let mut caps = kind.session_capabilities();
    let Some(agent_caps) = init_result.get("agentCapabilities") else {
        return caps;
    };
    let session_caps = agent_caps
        .get("sessionCapabilities")
        .unwrap_or(&Value::Null);
    if let Some(v) = capability_flag_present(session_caps, &["fork"])
        .or_else(|| capability_flag_present(agent_caps, &["fork"]))
    {
        caps.fork = if v {
            if caps.fork == ForkMode::SessionCopy {
                ForkMode::SessionCopy
            } else {
                ForkMode::Native
            }
        } else {
            ForkMode::Unsupported
        };
    }
    if let Some(v) = capability_flag_present(session_caps, &["resume"])
        .or_else(|| capability_flag_present(agent_caps, &["loadSession", "resume"]))
    {
        caps.resume = v;
    }
    if let Some(v) = capability_flag_present(session_caps, &["compact"])
        .or_else(|| capability_flag_present(agent_caps, &["compact"]))
    {
        caps.compact = v;
    }
    if let Some(v) = capability_flag_present(session_caps, &["rewind"])
        .or_else(|| capability_flag_present(agent_caps, &["rewind"]))
    {
        caps.rewind = v;
    }
    if let Some(v) = capability_flag_present(session_caps, &["steering"])
        .or_else(|| capability_flag_present(agent_caps, &["steering"]))
    {
        caps.steering = if v {
            if caps.steering == SteeringMode::MidTurn {
                SteeringMode::MidTurn
            } else {
                SteeringMode::Queued
            }
        } else {
            SteeringMode::Unsupported
        };
    }
    caps
}

fn extract_rpc_error_message(val: &Value) -> Option<String> {
    val.get("error").map(|err| {
        err.get("message")
            .and_then(Value::as_str)
            .map(sanitize_output)
            .unwrap_or_else(|| sanitize_output(&err.to_string()))
    })
}

fn rpc_id_matches(val: &Value, expected: u64) -> bool {
    val.get("id").and_then(Value::as_u64) == Some(expected)
        || val.get("id").and_then(Value::as_i64) == Some(expected as i64)
}

/// Reply safely to ACP server-initiated requests. Returns `true` when a
/// `session/request_permission` request was denied (`cancelled`).
fn reply_to_server_request(
    writer: &BoundedStdinWriter,
    val: &Value,
    deadline: Instant,
    provider: &'static str,
    timeout_secs: u64,
) -> bool {
    let Some(req_id) = val.get("id").cloned() else {
        return false;
    };
    let Some(method) = val.get("method").and_then(Value::as_str) else {
        return false;
    };
    let (resp, denied_perm) = if method == "session/request_permission" {
        (
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "outcome": { "outcome": "cancelled" } }
            }),
            true,
        )
    } else {
        (
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("method not supported: {method}") }
            }),
            false,
        )
    };
    let _ = writer.write_jsonrpc_bounded(&resp, deadline, provider, timeout_secs);
    denied_perm
}

fn make_acp_error(provider: &'static str, msg: String) -> AiError {
    let bounded: String = msg.chars().take(MAX_ACP_ERROR_SNIPPET_CHARS).collect();
    if is_not_authenticated_text(&bounded) {
        AiError::NotAuthenticated {
            provider,
            message: bounded,
        }
    } else {
        let retryable = classify_cooldown_trigger_error(&AiError::Cli {
            provider,
            message: bounded.clone(),
            retryable: false,
        })
        .is_some()
            || is_retryable_cli_error_raw(&bounded);
        AiError::Cli {
            provider,
            message: bounded,
            retryable,
        }
    }
}

struct AcpInitProbeResult {
    capabilities: AgentSessionCapabilities,
    auth_verified: Option<bool>,
}

/// Fast bounded `initialize` (+ optional non-interactive `authenticate` check for ACP
/// agents without `auth_status_args` that advertise `authMethods` containing `id: "login"`).
fn run_acp_initialize_probe(
    spec: &'static AcpDialectSpec,
    bin: &str,
    env: &BTreeMap<String, String>,
) -> Option<AcpInitProbeResult> {
    if spec.transport != AcpTransport::JsonRpcStdio || spec.acp_args.is_empty() {
        return None;
    }
    let provider = spec.kind.provider_name();
    let probe_dir = ProbeTempDir::create();
    let args: Vec<String> = spec.acp_args.iter().map(|s| (*s).to_string()).collect();
    let mut guard = spawn_acp_child(
        provider,
        bin,
        &args,
        env,
        probe_dir.as_ref().map(ProbeTempDir::path),
        None,
        None,
        None,
    )
    .ok()?;
    let stdin = guard.child.stdin.take()?;
    let stdout = guard.child.stdout.take()?;
    let _stderr_rx = spawn_bounded_stderr_reader(guard.child.stderr.take());
    let writer = BoundedStdinWriter::spawn(stdin);
    let rx = spawn_bounded_stdout_reader(stdout);
    let deadline = Instant::now() + Duration::from_secs(AGENT_PROBE_TIMEOUT_SECS.min(2));
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": { "name": "jeo-bot", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    writer
        .write_jsonrpc_bounded(&init, deadline, provider, AGENT_PROBE_TIMEOUT_SECS)
        .ok()?;
    let (capabilities, supports_login_auth_probe) = loop {
        let Ok(Some(val)) = recv_jsonrpc_value(&rx, deadline, provider, AGENT_PROBE_TIMEOUT_SECS)
        else {
            return None;
        };
        if val.get("method").is_some() && val.get("id").is_some() {
            let _ = reply_to_server_request(
                &writer,
                &val,
                deadline,
                provider,
                AGENT_PROBE_TIMEOUT_SECS,
            );
            continue;
        }
        if rpc_id_matches(&val, 1) {
            if val.get("error").is_some() {
                return None;
            }
            let res = val.get("result")?;
            let caps = parse_acp_capabilities(spec.kind, res);
            let has_login_method = spec.auth_status_args.is_empty()
                && res
                    .get("authMethods")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        arr.iter()
                            .any(|m| m.get("id").and_then(Value::as_str) == Some("login"))
                    });
            break (caps, has_login_method);
        }
    };

    let mut auth_verified = None;
    if supports_login_auth_probe && Instant::now() < deadline {
        let auth_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "authenticate",
            "params": { "methodId": "login" }
        });
        if writer
            .write_jsonrpc_bounded(&auth_req, deadline, provider, AGENT_PROBE_TIMEOUT_SECS)
            .is_ok()
        {
            while let Ok(Some(val)) =
                recv_jsonrpc_value(&rx, deadline, provider, AGENT_PROBE_TIMEOUT_SECS)
            {
                if val.get("method").is_some() && val.get("id").is_some() {
                    let _ = reply_to_server_request(
                        &writer,
                        &val,
                        deadline,
                        provider,
                        AGENT_PROBE_TIMEOUT_SECS,
                    );
                    continue;
                }
                if rpc_id_matches(&val, 2) {
                    if let Some(err) = val.get("error") {
                        let code = err.get("code").and_then(Value::as_i64);
                        let msg = err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if code == Some(-32000) || is_not_authenticated_text(msg) {
                            auth_verified = Some(false);
                        } else {
                            auth_verified = None;
                        }
                    } else {
                        auth_verified = Some(true);
                    }
                    break;
                }
            }
        }
    }

    Some(AcpInitProbeResult {
        capabilities,
        auth_verified,
    })
}

/// True bidirectional line-delimited JSON-RPC 2.0 ACP session over stdio (S-H2, N1-N6, P4-P5):
/// 1. `initialize` -> waits for `id: 1`, parses `agentCapabilities`
/// 2. `session/new` -> waits for `id: 2`, requires non-empty `result.sessionId`
/// 3. `session/prompt` (with `sessionId`) -> loops collecting strictly active-session
///    `agent_message_chunk` updates (applying `MAX_ACP_ANSWER_BYTES` only to kept text),
///    handles `session/request_permission`, inspects `stopReason`, errors on any denied
///    permission in coding mode, bounds stdin/stdout/stderr, and ALWAYS propagates JSON-RPC errors.
#[allow(clippy::too_many_arguments)]
fn run_acp_jsonrpc_session(
    provider: &'static str,
    kind: CliAgentKind,
    bin: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    model: Option<&str>,
    fresh_prompt: &str,
    resume_prompt: &str,
    fallback_model: &str,
    timeout_secs: u64,
    is_coding: bool,
    resume_session_id: Option<&str>,
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
    home_override: Option<&Path>,
) -> Result<(String, String, i32, Option<String>), AiError> {
    let deadline =
        Instant::now() + Duration::from_secs(timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS));
    let mut guard = spawn_acp_child(
        provider,
        bin,
        args,
        env,
        cwd,
        bot_slug,
        space_slug,
        home_override,
    )?;
    let stdin = guard.child.stdin.take().ok_or_else(|| AiError::Cli {
        provider,
        message: "ACP child stdin pipe unavailable".to_string(),
        retryable: false,
    })?;
    let stdout = guard.child.stdout.take().ok_or_else(|| AiError::Cli {
        provider,
        message: "ACP child stdout pipe unavailable".to_string(),
        retryable: false,
    })?;
    let stderr_rx = spawn_bounded_stderr_reader(guard.child.stderr.take());
    let writer = BoundedStdinWriter::spawn(stdin);
    let rx = spawn_bounded_stdout_reader(stdout);

    // Step 1: initialize
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": { "name": "jeo-bot", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    writer.write_jsonrpc_bounded(&init, deadline, provider, timeout_secs)?;
    let supports_load_session = loop {
        let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
            drop(guard);
            let stderr_bytes = collect_stderr_bounded(&stderr_rx);
            let err = sanitize_output(&String::from_utf8_lossy(&stderr_bytes));
            return Err(make_acp_error(
                provider,
                if err.is_empty() {
                    "ACP agent closed stdout before initialize response".to_string()
                } else {
                    err
                },
            ));
        };
        if val.get("method").is_some() && val.get("id").is_some() {
            let _ = reply_to_server_request(&writer, &val, deadline, provider, timeout_secs);
            continue;
        }
        if rpc_id_matches(&val, 1) {
            if let Some(err_msg) = extract_rpc_error_message(&val) {
                return Err(make_acp_error(provider, err_msg));
            }
            break val
                .get("result")
                .and_then(|r| r.get("agentCapabilities"))
                .and_then(|c| c.get("loadSession"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
    };

    // Step 2: session/load when resuming a real prior ACP sessionId (and agent advertises loadSession),
    // otherwise fall back cleanly to session/new (full history is already in `prompt`).
    let cwd_str = cwd
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());
    let mut served_model: Option<String> = None;
    let mut loaded_sid: Option<String> = None;
    if let Some(prev_sid) = resume_session_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && supports_load_session)
    {
        let load_req = json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "session/load",
            "params": {
                "sessionId": prev_sid,
                "cwd": cwd_str,
                "mcpServers": [],
            }
        });
        if writer
            .write_jsonrpc_bounded(&load_req, deadline, provider, timeout_secs)
            .is_ok()
        {
            loop {
                let Ok(Some(val)) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)
                else {
                    break;
                };
                if val.get("method").is_some() && val.get("id").is_some() {
                    let _ =
                        reply_to_server_request(&writer, &val, deadline, provider, timeout_secs);
                    continue;
                }
                if rpc_id_matches(&val, 20) {
                    if extract_rpc_error_message(&val).is_none() {
                        if let Some(m) = val
                            .get("result")
                            .and_then(|r| r.get("model"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                        {
                            served_model = Some(m.trim().to_string());
                        }
                        loaded_sid = Some(
                            val.get("result")
                                .and_then(|r| r.get("sessionId").or_else(|| r.get("session_id")))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .unwrap_or(prev_sid)
                                .to_string(),
                        );
                    }
                    break;
                }
            }
        }
    }

    let effective_prompt = if loaded_sid.is_some() {
        resume_prompt
    } else {
        fresh_prompt
    };
    let session_id = if let Some(existing) = loaded_sid {
        existing
    } else {
        let mut new_params = json!({
            "cwd": cwd_str,
            "mcpServers": [],
        });
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            new_params["model"] = Value::String(m.to_string());
        }
        let session_new = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": new_params
        });
        writer.write_jsonrpc_bounded(&session_new, deadline, provider, timeout_secs)?;
        loop {
            let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
                drop(guard);
                let stderr_bytes = collect_stderr_bounded(&stderr_rx);
                let err = sanitize_output(&String::from_utf8_lossy(&stderr_bytes));
                return Err(make_acp_error(
                    provider,
                    if err.is_empty() {
                        "ACP agent closed stdout before session/new response".to_string()
                    } else {
                        err
                    },
                ));
            };
            if val.get("method").is_some() && val.get("id").is_some() {
                let _ = reply_to_server_request(&writer, &val, deadline, provider, timeout_secs);
                continue;
            }
            if rpc_id_matches(&val, 2) {
                if let Some(err_msg) = extract_rpc_error_message(&val) {
                    return Err(make_acp_error(provider, err_msg));
                }
                if let Some(m) = val
                    .get("result")
                    .and_then(|r| r.get("model"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    served_model = Some(m.trim().to_string());
                }
                let sid = val
                    .get("result")
                    .and_then(|r| r.get("sessionId").or_else(|| r.get("session_id")))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| AiError::Cli {
                        provider,
                        message: "ACP session/new response missing non-empty result.sessionId"
                            .to_string(),
                        retryable: false,
                    })?;
                break sid.to_string();
            }
        }
    };

    // Step 3: session/prompt carrying the sessionId returned by session/new
    let session_prompt = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "session/prompt",
        "params": {
            "sessionId": session_id,
            "agent": kind.as_str(),
            "prompt": [{ "type": "text", "text": effective_prompt }]
        }
    });
    writer.write_jsonrpc_bounded(&session_prompt, deadline, provider, timeout_secs)?;

    // Step 4: stream strictly filtered updates, handle permission requests, inspect stopReason
    let mut chunks = Vec::new();
    let mut answer_bytes = 0usize;
    let mut result_text: Option<String> = None;
    let mut stop_reason: Option<String> = None;
    let mut permission_denied = false;
    loop {
        let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
            drop(guard);
            let stderr_bytes = collect_stderr_bounded(&stderr_rx);
            let err = sanitize_output(&String::from_utf8_lossy(&stderr_bytes));
            return Err(make_acp_error(
                provider,
                if err.is_empty() {
                    "ACP agent closed stdout before session/prompt response".to_string()
                } else {
                    err
                },
            ));
        };
        if val.get("method").is_some() {
            if val.get("id").is_some() {
                if reply_to_server_request(&writer, &val, deadline, provider, timeout_secs) {
                    permission_denied = true;
                }
                continue;
            }
            if let Some(txt) = extract_agent_message_chunk(&val, Some(&session_id)) {
                answer_bytes = answer_bytes.saturating_add(txt.len());
                if answer_bytes > MAX_ACP_ANSWER_BYTES {
                    return Err(AiError::Cli {
                        provider,
                        message: format!(
                            "ACP assistant output exceeded {MAX_ACP_ANSWER_BYTES} byte limit"
                        ),
                        retryable: false,
                    });
                }
                chunks.push(txt.to_string());
            }
            continue;
        }
        if rpc_id_matches(&val, 3) {
            // ALWAYS propagate JSON-RPC error even after partial streaming text arrived!
            if let Some(err_msg) = extract_rpc_error_message(&val) {
                return Err(make_acp_error(provider, err_msg));
            }
            if let Some(res) = val.get("result") {
                if let Some(sr) = res
                    .get("stopReason")
                    .or_else(|| res.get("stop_reason"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    stop_reason = Some(sr.to_ascii_lowercase());
                }
                if let Some(m) = res
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    served_model = Some(m.trim().to_string());
                }
                if let Some(txt) = res
                    .get("text")
                    .or_else(|| res.get("output"))
                    .or_else(|| res.get("result"))
                    .or_else(|| res.get("content"))
                    .and_then(Value::as_str)
                {
                    if !txt.trim().is_empty() {
                        result_text = Some(txt.to_string());
                    }
                } else if let Some(arr) = res.get("content").and_then(Value::as_array) {
                    let parts: Vec<&str> = arr
                        .iter()
                        .filter_map(|item| item.get("text").and_then(Value::as_str))
                        .collect();
                    if !parts.is_empty() {
                        result_text = Some(parts.join(""));
                    }
                }
            }
            break;
        }
    }

    drop(writer);
    let text = if !chunks.is_empty() {
        sanitize_output(&chunks.join(""))
    } else if let Some(txt) = result_text {
        sanitize_output(&txt)
    } else {
        String::new()
    };
    if let Some(ref sr) = stop_reason {
        if matches!(
            sr.as_str(),
            "cancelled" | "canceled" | "refusal" | "denied" | "permission_denied"
        ) {
            return Err(AiError::Cli {
                provider,
                message: format!("ACP turn aborted (stopReason={sr})"),
                retryable: false,
            });
        }
    }
    if is_coding && permission_denied {
        let snippet: String = text.trim().chars().take(240).collect();
        let message = if snippet.is_empty() {
            "ACP coding turn aborted after permission request was denied".to_string()
        } else {
            format!("ACP coding turn aborted after permission request was denied: {snippet}")
        };
        return Err(AiError::Cli {
            provider,
            message,
            retryable: false,
        });
    }
    if permission_denied && text.trim().is_empty() {
        return Err(AiError::Cli {
            provider,
            message: "ACP turn aborted after permission request was denied".to_string(),
            retryable: false,
        });
    }
    let final_model = served_model.unwrap_or_else(|| fallback_model.to_string());
    let exit_code = guard
        .child
        .try_wait()
        .ok()
        .flatten()
        .and_then(|s| s.code())
        .unwrap_or(0);
    drop(guard);
    // N2: Never block unconditionally on stderr EOF (background children may keep stderr open).
    let _ = collect_stderr_bounded(&stderr_rx);
    Ok((text, final_model, exit_code, Some(session_id)))
}

pub struct GenericAcpAdapter {
    spec: &'static AcpDialectSpec,
}

impl GenericAcpAdapter {
    pub fn new(kind: CliAgentKind) -> Option<Self> {
        acp_spec_for(kind).map(|spec| Self { spec })
    }

    fn build_catalog(&self, logged_in: bool) -> Vec<AgentModelInfo> {
        let locked_reason = if logged_in {
            None
        } else {
            Some(format!("Run `{}` to unlock", self.spec.kind.login_hint()))
        };
        self.spec
            .catalog
            .iter()
            .enumerate()
            .map(|(idx, (id, display, thinking))| AgentModelInfo {
                agent: self.spec.kind,
                id: (*id).to_string(),
                display_name: (*display).to_string(),
                source: ModelSource::Catalog,
                available: logged_in,
                is_default: idx == 0,
                roles: if self.spec.supports_chat {
                    vec![AgentRole::Chat, AgentRole::Coding]
                } else {
                    vec![AgentRole::Coding]
                },
                supports_thinking: *thinking,
                locked_reason: locked_reason.clone(),
            })
            .collect()
    }
}

impl CliAgentAdapter for GenericAcpAdapter {
    fn kind(&self) -> CliAgentKind {
        self.spec.kind
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        self.spec.catalog
    }

    fn default_model_hint(&self) -> &'static str {
        self.spec.default_model
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let provider = self.spec.kind.provider_name();
        let Ok(env) = build_cli_agent_env_with_profile(self.spec.kind, None, profile_dir) else {
            return unavailable_probe(self.spec.supports_chat, true, true);
        };
        let Ok(version) = probe_version(provider, bin, &env) else {
            return unavailable_probe(self.spec.supports_chat, true, true);
        };

        // Run bounded ACP initialize (+ non-interactive authenticate probe when supported)
        // first so P1 and S-L8 reflect real CLI auth & dynamic capabilities honestly.
        let init_probe = if self.spec.transport == AcpTransport::JsonRpcStdio {
            run_acp_initialize_probe(self.spec, bin, &env)
        } else {
            None
        };
        let capabilities_override = init_probe.as_ref().map(|p| p.capabilities.clone());

        let (logged_in, auth_method, auth_note_extra) = if !self.spec.auth_status_args.is_empty() {
            let args: Vec<String> = self
                .spec
                .auth_status_args
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            let probe_dir = ProbeTempDir::create();
            let cwd = probe_dir.as_ref().map(ProbeTempDir::path);
            let res = run_cli_bounded(
                provider,
                bin,
                &args,
                &env,
                cwd,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            );
            drop(probe_dir);
            match res {
                Ok(out) => {
                    let combined = format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    );
                    let clean = sanitize_output(&combined);
                    let is_ok = out.status.success() && !is_not_authenticated_text(&clean);
                    (
                        is_ok,
                        is_ok.then(|| format!("acp:{}", self.spec.transport.as_str())),
                        None,
                    )
                }
                Err(_) => (false, None, None),
            }
        } else if let Some(verified) = init_probe.as_ref().and_then(|p| p.auth_verified) {
            if verified {
                (
                    true,
                    Some("acp:authenticate".to_string()),
                    Some("verified via ACP authenticate"),
                )
            } else {
                let hint = if self.spec.kind == CliAgentKind::Kimi {
                    Some("not authenticated (run `kimi login`)")
                } else {
                    Some("not authenticated")
                };
                (false, None, hint)
            }
        } else {
            // N9/P1: Fallback to real local env/credential tokens ($KIMI_CODE_HOME or ~/.kimi-code).
            detect_local_acp_auth(self.spec.kind, &env, profile_dir)
        };

        let discovered = if logged_in && !self.spec.models_args.is_empty() {
            probe_agent_models(
                self.spec.kind,
                bin,
                self.spec.models_args,
                &env,
                logged_in,
                if self.spec.supports_chat {
                    vec![AgentRole::Chat, AgentRole::Coding]
                } else {
                    vec![AgentRole::Coding]
                },
            )
        } else {
            Vec::new()
        };
        let models = if !discovered.is_empty() {
            discovered
        } else {
            self.build_catalog(logged_in)
        };
        let default_model = models
            .first()
            .map(|m| m.id.clone())
            .or_else(|| Some(self.spec.default_model.to_string()));
        let auth_note = match auth_note_extra {
            Some(extra) => format!("ACP transport: {} ({extra})", self.spec.transport.as_str()),
            None => format!("ACP transport: {}", self.spec.transport.as_str()),
        };
        AgentProbeResult {
            installed: true,
            version,
            cli_session_logged_in: logged_in,
            auth_source: if logged_in {
                AuthSource::CliSession
            } else {
                AuthSource::None
            },
            auth_method,
            account_label: None,
            default_model,
            models,
            supports_chat: self.spec.supports_chat,
            supports_coding: true,
            supports_model_discovery: !self.spec.models_args.is_empty(),
            auth_note: Some(auth_note),
            capabilities_override,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        self.spec
            .login_args
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }

    fn logout_argv(&self) -> Vec<String> {
        self.spec
            .logout_args
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }

    fn build_chat_argv(
        &self,
        _req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        if !self.spec.supports_chat {
            return None;
        }
        let mut args: Vec<String> = self
            .spec
            .chat_args
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        if let (Some(flag), Some(m)) = (self.spec.model_flag, model) {
            if validate_agent_model_id(m).is_ok() {
                args.push(flag.to_string());
                args.push(m.to_string());
            }
        }
        Some(args)
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        prompt: &str,
        _thinking: ThinkingLevel,
        prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args: Vec<String> = self
            .spec
            .coding_args
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        if let (Some(flag), Some(m)) = (self.spec.model_flag, model) {
            if !m.trim().is_empty() {
                args.push(flag.to_string());
                args.push(m.to_string());
            }
        }
        if self.spec.transport == AcpTransport::CliFlag {
            if let (Some(pflag), Some(pf)) = (self.spec.prompt_file_flag, prompt_file) {
                args.push(pflag.to_string());
                args.push(pf.to_string_lossy().into_owned());
            }
            args.push("--cwd".to_string());
            args.push(workspace.to_string_lossy().into_owned());
            args.push("--".to_string());
            args.push(prompt.to_string());
            (args, false)
        } else {
            (args, true)
        }
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let provider = self.spec.kind.provider_name();
        if !self.spec.supports_chat {
            return Err(AiError::Cli {
                provider,
                message: format!(
                    "{} does not support read-only chat",
                    self.spec.kind.as_str()
                ),
                retryable: false,
            });
        }
        let model = validate_optional_model(provider, req.model.as_deref())?;
        let env = build_cli_agent_env_with_profile(
            self.spec.kind,
            req.claude_config_dir.as_deref(),
            req.profile_dir.as_deref(),
        )
        .map_err(|msg| AiError::Cli {
            provider,
            message: msg,
            retryable: false,
        })?;
        let merged_system =
            crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref());
        let rendered_user =
            crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt);
        let prompt = compose_cli_prompt(&merged_system, &rendered_user);
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        let cwd = req
            .workspace
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(Path::new);

        let mut args: Vec<String> = self
            .spec
            .chat_args
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        if let (Some(flag), Some(m)) = (self.spec.model_flag, model.as_deref()) {
            args.push(flag.to_string());
            args.push(m.to_string());
        }

        let fallback_model = model.as_deref().unwrap_or(self.spec.default_model);
        let (text, served_model, native_session_id) = match self.spec.transport {
            AcpTransport::JsonRpcStdio => {
                // R2-M9 + R3-M2 + R3-M3: send latest user turn (plus attached rules/summary on
                // first resumed turn and current-turn recalled context) when session/load succeeded;
                // replay full history/rules/summary only on session/new.
                let resume_prompt = crate::prepend_resume_user_context(
                    req.resume_rules_preamble.as_deref(),
                    req.resume_recalled_context.as_deref(),
                    &req.user_prompt,
                );
                let (t, m, _, nsid) = run_acp_jsonrpc_session(
                    provider,
                    self.spec.kind,
                    bin,
                    &args,
                    &env,
                    cwd,
                    model.as_deref(),
                    &prompt,
                    &resume_prompt,
                    fallback_model,
                    timeout_secs,
                    false,
                    req.resume_session_id.as_deref(),
                    (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
                    None,
                    None,
                )?;
                (t, m, nsid)
            }
            AcpTransport::CliFlag => {
                let _prompt_file_guard = if let Some(pflag) = self.spec.prompt_file_flag {
                    if !merged_system.trim().is_empty() {
                        let pf = PrivatePromptFile::create(&merged_system)?;
                        args.push(pflag.to_string());
                        args.push(pf.path().to_string_lossy().into_owned());
                        Some(pf)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let user_payload = if self.spec.prompt_file_flag.is_some() {
                    rendered_user.clone()
                } else {
                    prompt.clone()
                };
                let safe_user = if user_payload.starts_with('-') {
                    format!("Prompt:\n{user_payload}")
                } else {
                    user_payload
                };
                args.push("--".to_string());
                args.push(safe_user);
                let out = run_cli_bounded_with_context(
                    provider,
                    bin,
                    &args,
                    &env,
                    cwd,
                    None,
                    timeout_secs,
                    (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
                    None,
                    None,
                )?;
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !out.status.success() {
                    let raw_err = format!("{stderr}\n{stdout}");
                    if is_not_authenticated_text(&raw_err) {
                        return Err(AiError::NotAuthenticated {
                            provider,
                            message: sanitize_output(&raw_err),
                        });
                    }
                    let retryable = is_retryable_cli_error_raw(&raw_err);
                    return Err(AiError::Cli {
                        provider,
                        message: sanitize_output(&raw_err),
                        retryable,
                    });
                }
                let (t, m, is_rpc_err) = parse_acp_output(&stdout, fallback_model);
                if is_rpc_err {
                    return Err(make_acp_error(provider, t));
                }
                (t, m, None)
            }
        };

        Ok(ChatResponse {
            provider: ProviderKind::from_cli_agent(self.spec.kind),
            model: served_model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: req.thinking.or(Some(ThinkingLevel::Auto)),
            thinking_note: Some(format!("ACP transport: {}", self.spec.transport.as_str())),
            tool_calls: Vec::new(),
            stop_reason: None,
            account_rotation: None,
            usage: None,
            review_status: None,
            native_session_id,
            needs_confirm: false,
        })
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let provider = self.spec.kind.provider_name();
        let model = validate_optional_model(provider, req.model.as_deref())?;
        let env = build_cli_agent_env_with_profile(
            self.spec.kind,
            req.claude_config_dir.as_deref(),
            req.profile_dir.as_deref(),
        )
        .map_err(|msg| AiError::Cli {
            provider,
            message: msg,
            retryable: false,
        })?;
        let merged_system =
            crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref());
        let rendered_user =
            crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt);
        let prompt = compose_cli_prompt(&merged_system, &rendered_user);
        let _pf_guard = if self.spec.transport == AcpTransport::CliFlag
            && self.spec.prompt_file_flag.is_some()
            && !merged_system.trim().is_empty()
        {
            Some(PrivatePromptFile::create(&merged_system)?)
        } else {
            None
        };
        let (args, uses_stdin) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            if _pf_guard.is_some() {
                &rendered_user
            } else {
                &prompt
            },
            req.thinking,
            _pf_guard.as_ref().map(|p| p.path()),
            None,
        );
        let start = Instant::now();
        let fallback_model = model.as_deref().unwrap_or(self.spec.default_model);
        let timeout_secs = req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS);
        let (output, served_model, exit_code, native_session_id) = if uses_stdin {
            let resume_prompt = crate::prepend_resume_user_context(
                req.resume_rules_preamble.as_deref(),
                req.resume_recalled_context.as_deref(),
                &req.user_prompt,
            );
            run_acp_jsonrpc_session(
                provider,
                self.spec.kind,
                bin,
                &args,
                &env,
                Some(&req.workspace),
                model.as_deref(),
                &prompt,
                &resume_prompt,
                fallback_model,
                timeout_secs,
                true,
                req.resume_session_id.as_deref(),
                req.bot_slug.as_deref(),
                req.space_slug.as_deref(),
                req.jeo_bot_home.as_deref(),
            )?
        } else {
            let out = run_cli_bounded_with_context(
                provider,
                bin,
                &args,
                &env,
                Some(&req.workspace),
                None,
                timeout_secs,
                req.bot_slug.as_deref(),
                req.space_slug.as_deref(),
                req.jeo_bot_home.as_deref(),
            )?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            if !out.status.success() {
                let raw_err = format!("{stderr}\n{stdout}");
                if is_not_authenticated_text(&raw_err) {
                    return Err(AiError::NotAuthenticated {
                        provider,
                        message: sanitize_output(&raw_err),
                    });
                }
                let retryable = is_retryable_cli_error_raw(&raw_err);
                return Err(AiError::Cli {
                    provider,
                    message: sanitize_output(&raw_err),
                    retryable,
                });
            }
            let (o, m, is_rpc_err) = parse_acp_output(&stdout, fallback_model);
            if is_rpc_err {
                return Err(make_acp_error(provider, o));
            }
            (o, m, out.status.code().unwrap_or(0), None)
        };
        let latency_ms = start.elapsed().as_millis() as u64;
        Ok(CliCodingOutput {
            model: served_model,
            output,
            exit_code,
            latency_ms,
            native_session_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn make_mock_acp_script(name: &str, py_body: &str) -> (std::path::PathBuf, String) {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-acp-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let bin = dir.join(name);
        fs::write(&bin, format!("#!/usr/bin/env python3\n{py_body}\n")).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        (dir, bin.to_string_lossy().into_owned())
    }

    #[test]
    fn wave2_s_h2_bidirectional_acp_session_permission_error_and_caps() {
        let py = r#"
import json, sys
args = sys.argv[1:]
if args == ["--version"]:
    print("grok 1.0.0-mock")
    sys.exit(0)
if args == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
if args == ["models"]:
    print("grok-4\n")
    sys.exit(0)
session_id = "sess-real-99"
saw_perm_reply = False
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1,"agentCapabilities":{"fork":True}}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":session_id,"model":"grok-4-live"}}), flush=True)
    elif method == "session/prompt":
        if msg.get("params", {}).get("sessionId") != session_id:
            print(json.dumps({"jsonrpc":"2.0","id":mid,"error":{"code":-32602,"message":"missing sessionId"}}), flush=True)
            continue
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session_id,"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"partial-"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":77,"method":"session/request_permission","params":{"tool":"shell"}}), flush=True)
    elif mid == 77:
        saw_perm_reply = (msg.get("result", {}).get("outcome", {}).get("outcome") == "cancelled")
        if saw_perm_reply:
            print(json.dumps({"jsonrpc":"2.0","id":3,"result":{"text":"done","model":"grok-4-live"}}), flush=True)
            sys.exit(0)
"#;
        let (dir, bin) = make_mock_acp_script("grok-strict", py);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let probe = adapter.probe(&bin, None);
        assert!(probe.installed && probe.cli_session_logged_in);
        assert_eq!(
            probe.capabilities_override.as_ref().map(|c| c.fork),
            Some(ForkMode::Native),
            "S-L8: expected fork=Native reflected from initialize"
        );
        let resp = adapter
            .chat(
                &bin,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hello".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .expect("strict bidirectional ACP must succeed");
        assert_eq!(resp.text, "partial-");
        assert_eq!(resp.model, "grok-4-live");
        let _ = fs::remove_dir_all(&dir);

        // Partial text followed by RPC error on id=3 MUST return error
        let py_err = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-err"}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"update":{"content":{"text":"partial-leak"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"error":{"code":-32000,"message":"boom after partial"}}), flush=True)
        sys.exit(0)
"#;
        let (dir2, bin2) = make_mock_acp_script("grok-err", py_err);
        let err = adapter
            .chat(
                &bin2,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hello".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("boom after partial"),
            "RPC error after partial chunk was swallowed: {err}"
        );
        let _ = fs::remove_dir_all(&dir2);

        // parse_acp_output must also prioritize RPC error over partial chunks
        let (txt, _, is_err) = parse_acp_output(
            "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"half\"}}}}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"error\":{\"message\":\"rpc fail\"}}",
            "fallback",
        );
        assert!(is_err && txt.contains("rpc fail"));
    }

    #[test]
    fn wave2_s_h2_kimi_never_runs_auth_status_or_models() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-kimi-probe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("argv.log");
        let bin = dir.join("kimi");
        fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = \"--version\" ]; then echo 'kimi 0.1.0'; exit 0; fi\nexit 0\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let adapter = GenericAcpAdapter::new(CliAgentKind::Kimi).unwrap();
        let empty_profile = dir.join("empty-home");
        fs::create_dir_all(&empty_profile).unwrap();
        let probe = adapter.probe_with_profile(bin.to_str().unwrap(), None, Some(&empty_profile));
        assert!(probe.installed);
        assert!(
            !probe.cli_session_logged_in,
            "N9: clean-home kimi without credentials must report logged_in=false"
        );
        let logged = fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !logged.contains("auth status"),
            "kimi called auth status: {logged}"
        );
        assert!(!logged.contains("models"), "kimi called models: {logged}");
        // N9: Authentication required must classify as NotAuthenticated
        let err = make_acp_error("kimi-acp", "Authentication required".to_string());
        assert!(matches!(err, AiError::NotAuthenticated { .. }), "{err:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n1_acp_filters_thought_user_and_foreign_session_chunks() {
        let py = r#"
import json, sys
if sys.argv[1:] == ["--version"]:
    print("grok 1.0")
    sys.exit(0)
sid = "sess-active-1"
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":sid}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"agent_thought_chunk","content":{"text":"SECRET_THOUGHT"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"user_message_chunk","content":{"text":"ECHOED_USER"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess-other","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"FOREIGN_SESSION"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"tool_call","content":{"text":"TOOL_NOISE"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"ONLY_REAL_ANSWER"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (dir, bin) = make_mock_acp_script("grok-n1", py);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let resp = adapter
            .chat(
                &bin,
                &ChatRequest {
                    bot_slug: "n1".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .expect("n1 chat succeeds");
        assert_eq!(resp.text, "ONLY_REAL_ANSWER");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n2_acp_stalled_stdin_aborts_and_stderr_holding_child_returns_fast() {
        // (a) 270 KiB prompt to agent that never reads stdin aborts within deadline
        let py_stall = r#"
import json, sys, time
for _ in range(2):
    line = sys.stdin.readline()
    msg = json.loads(line)
    if msg["method"] == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":1}}), flush=True)
    elif msg["method"] == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"sessionId":"s-stall"}}), flush=True)
time.sleep(30)
"#;
        let (dir1, bin1) = make_mock_acp_script("grok-n2-stall", py_stall);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let t0 = Instant::now();
        let err = adapter
            .chat(
                &bin1,
                &ChatRequest {
                    bot_slug: "n2a".into(),
                    user_prompt: "A".repeat(270 * 1024),
                    timeout_secs: Some(2),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(matches!(err, AiError::Timeout { .. }), "{err:?}");
        assert!(
            t0.elapsed() < Duration::from_secs(4),
            "stalled stdin took {:?}",
            t0.elapsed()
        );
        let _ = fs::remove_dir_all(&dir1);

        // (b) Background child keeping stderr open must not delay return
        let py_stderr = r#"
import json, subprocess, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-errhold"}}), flush=True)
    elif method == "session/prompt":
        subprocess.Popen(["sleep", "20"], stdout=subprocess.DEVNULL, start_new_session=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-errhold","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"FAST_OK"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (dir2, bin2) = make_mock_acp_script("grok-n2-stderr", py_stderr);
        let t1 = Instant::now();
        let resp = adapter
            .chat(
                &bin2,
                &ChatRequest {
                    bot_slug: "n2b".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .expect("stderr-holding child must return fast");
        assert_eq!(resp.text, "FAST_OK");
        assert!(
            t1.elapsed() < Duration::from_secs(2),
            "stderr-holding child delayed return: {:?}",
            t1.elapsed()
        );
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn n3_acp_bounded_stdout_rejects_oversized_line_and_endless_stream() {
        let py_one = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-n3a"}}), flush=True)
    elif method == "session/prompt":
        chunk = "x" * 65536
        for _ in range(200):
            sys.stdout.write(chunk)
            sys.stdout.flush()
        break
"#;
        let (dir1, bin1) = make_mock_acp_script("grok-n3-line", py_one);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let e1 = adapter
            .chat(
                &bin1,
                &ChatRequest {
                    bot_slug: "n3a".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(e1.to_string().contains("byte limit"), "{e1}");
        let _ = fs::remove_dir_all(&dir1);

        let py_many = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-n3b"}}), flush=True)
    elif method == "session/prompt":
        chunk = json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-n3b","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"a" * 8000}}}})
        for _ in range(700):
            print(chunk, flush=True)
        break
"#;
        let (dir2, bin2) = make_mock_acp_script("grok-n3-many", py_many);
        let e2 = adapter
            .chat(
                &bin2,
                &ChatRequest {
                    bot_slug: "n3b".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(e2.to_string().contains("byte limit"), "{e2}");
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    #[cfg(unix)]
    fn n4_acp_kills_term_trapping_grandchild_when_leader_exits_on_term() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-n4-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("grandchild.pid");
        let py = format!(
            r#"
import json, os, signal, subprocess, sys, time
child = subprocess.Popen(
    ["/bin/sh", "-c", "trap '' TERM; echo $$ > '{pid}'; sleep 30"],
    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
)
for _ in range(100):
    if os.path.exists('{pid}') and os.path.getsize('{pid}') > 0:
        break
    time.sleep(0.02)
def on_term(_s, _f):
    sys.exit(0)
signal.signal(signal.SIGTERM, on_term)
for line in sys.stdin:
    msg = json.loads(line.strip())
    if msg.get("method") == "initialize":
        print(json.dumps({{"jsonrpc":"2.0","id":msg["id"],"result":{{"protocolVersion":1}}}}), flush=True)
    elif msg.get("method") == "session/new":
        print(json.dumps({{"jsonrpc":"2.0","id":msg["id"],"result":{{"sessionId":"s-n4"}}}}), flush=True)
    elif msg.get("method") == "session/prompt":
        time.sleep(30)
"#,
            pid = pid_file.display()
        );
        let (dir_b, bin) = make_mock_acp_script("grok-n4", &py);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let _ = adapter.chat(
            &bin,
            &ChatRequest {
                bot_slug: "n4".into(),
                user_prompt: "hi".into(),
                timeout_secs: Some(2),
                ..Default::default()
            },
        );
        thread::sleep(Duration::from_millis(200));
        let gpid: String = fs::read_to_string(&pid_file).unwrap().trim().to_string();
        let alive = {
            let _spawn_guard = crate::spawn_lock();
            Command::new("/bin/kill")
                .args(["-0", &gpid])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        if alive {
            let _spawn_guard = crate::spawn_lock();
            let _ = Command::new("/bin/kill").args(["-9", &gpid]).status();
        }
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_b);
        assert!(!alive, "N4: TERM-trapping grandchild pid={gpid} survived!");
    }

    #[test]
    fn n5_and_n6_acp_stop_reason_abort_and_200kib_stderr_succeeds() {
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        for sr in ["cancelled", "refusal"] {
            let py = format!(
                r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({{"jsonrpc":"2.0","id":mid,"result":{{"protocolVersion":1}}}}), flush=True)
    elif method == "session/new":
        print(json.dumps({{"jsonrpc":"2.0","id":mid,"result":{{"sessionId":"s-n5"}}}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({{"jsonrpc":"2.0","id":mid,"result":{{"stopReason":"{sr}"}}}}), flush=True)
        sys.exit(0)
"#
            );
            let (dir, bin) = make_mock_acp_script(&format!("grok-n5-{sr}"), &py);
            let err = adapter
                .chat(
                    &bin,
                    &ChatRequest {
                        bot_slug: "n5".into(),
                        user_prompt: "hi".into(),
                        timeout_secs: Some(5),
                        ..Default::default()
                    },
                )
                .unwrap_err();
            assert!(err.to_string().contains(sr), "expected {sr} in {err}");
            let _ = fs::remove_dir_all(&dir);
        }

        // N6: 200 KiB stderr + valid answer must succeed without SIGPIPE
        let py_stderr = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-n6"}}), flush=True)
    elif method == "session/prompt":
        sys.stderr.write("E" * (200 * 1024))
        sys.stderr.flush()
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-n6","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"STDERR_200K_OK"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (dir_s, bin_s) = make_mock_acp_script("grok-n6", py_stderr);
        let resp = adapter
            .chat(
                &bin_s,
                &ChatRequest {
                    bot_slug: "n6".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .expect("N6: 200 KiB stderr must not SIGPIPE-kill agent");
        assert_eq!(resp.text, "STDERR_200K_OK");
        let _ = fs::remove_dir_all(&dir_s);
    }

    #[test]
    fn p1_kimi_code_home_detection_and_acp_authenticate_probe() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-p1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1) Clean home -> false
        let clean = dir.join("clean");
        fs::create_dir_all(&clean).unwrap();
        let mut env_clean = BTreeMap::new();
        env_clean.insert("HOME".into(), clean.to_string_lossy().into_owned());
        assert!(!detect_local_acp_auth(CliAgentKind::Kimi, &env_clean, None).0);

        // 2) Leftover ~/.kimi/credentials/kimi-code.json ONLY -> false
        let stale = dir.join("stale");
        fs::create_dir_all(stale.join(".kimi/credentials")).unwrap();
        fs::write(
            stale.join(".kimi/credentials/kimi-code.json"),
            r#"{"access_token":"stale-old-tok"}"#,
        )
        .unwrap();
        let mut env_stale = BTreeMap::new();
        env_stale.insert("HOME".into(), stale.to_string_lossy().into_owned());
        assert!(!detect_local_acp_auth(CliAgentKind::Kimi, &env_stale, None).0);

        // 3) API key in ~/.kimi-code/config.toml -> true
        let kc_toml = dir.join("kc_toml");
        fs::create_dir_all(kc_toml.join(".kimi-code")).unwrap();
        fs::write(
            kc_toml.join(".kimi-code/config.toml"),
            "default_model = \"m\"\n[providers.m]\napi_key = \"sk-fake-123\"\n",
        )
        .unwrap();
        let mut env_toml = BTreeMap::new();
        env_toml.insert("HOME".into(), kc_toml.to_string_lossy().into_owned());
        assert!(detect_local_acp_auth(CliAgentKind::Kimi, &env_toml, None).0);

        // 4) OAuth token in ~/.kimi-code/credentials/kimi-code.json -> true
        let kc_oauth = dir.join("kc_oauth");
        fs::create_dir_all(kc_oauth.join(".kimi-code/credentials")).unwrap();
        fs::write(
            kc_oauth.join(".kimi-code/credentials/kimi-code.json"),
            r#"{"access_token":"oauth-tok-123"}"#,
        )
        .unwrap();
        let mut env_oauth = BTreeMap::new();
        env_oauth.insert("HOME".into(), kc_oauth.to_string_lossy().into_owned());
        assert!(detect_local_acp_auth(CliAgentKind::Kimi, &env_oauth, None).0);

        // 5) $KIMI_CODE_HOME override -> true
        let custom = dir.join("custom-kimi");
        fs::create_dir_all(&custom).unwrap();
        fs::write(custom.join("config.toml"), "api_key = \"sk-custom\"\n").unwrap();
        let mut env_custom = BTreeMap::new();
        env_custom.insert("HOME".into(), clean.to_string_lossy().into_owned());
        env_custom.insert(
            "KIMI_CODE_HOME".into(),
            custom.to_string_lossy().into_owned(),
        );
        assert!(detect_local_acp_auth(CliAgentKind::Kimi, &env_custom, None).0);

        // 6) ACP initialize+authenticate probe: {} => logged_in=true, -32000 => logged_in=false
        let py_ok = r#"
import json, sys
if sys.argv[1:] == ["--version"]:
    print("kimi 0.34.0-mock")
    sys.exit(0)
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, m = msg.get("id"), msg.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1,"authMethods":[{"id":"login"}],"agentCapabilities":{"sessionCapabilities":{"fork":{}}}}}), flush=True)
    elif m == "authenticate":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{}}), flush=True)
        sys.exit(0)
"#;
        let (dok, bin_ok) = make_mock_acp_script("kimi-auth-ok", py_ok);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Kimi).unwrap();
        let p_ok = adapter.probe_with_profile(&bin_ok, None, Some(&clean));
        assert!(p_ok.installed && p_ok.cli_session_logged_in);
        assert_eq!(p_ok.auth_method.as_deref(), Some("acp:authenticate"));

        let py_no = r#"
import json, sys
if sys.argv[1:] == ["--version"]:
    print("kimi 0.34.0-mock")
    sys.exit(0)
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, m = msg.get("id"), msg.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1,"authMethods":[{"id":"login"}]}}), flush=True)
    elif m == "authenticate":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"error":{"code":-32000,"message":"Authentication required"}}), flush=True)
        sys.exit(0)
"#;
        let (dno, bin_no) = make_mock_acp_script("kimi-auth-no", py_no);
        let p_no = adapter.probe_with_profile(&bin_no, None, Some(&kc_toml));
        assert!(p_no.installed && !p_no.cli_session_logged_in);

        let _ = fs::remove_dir_all(&dok);
        let _ = fs::remove_dir_all(&dno);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn p4_acp_allows_long_thought_stream_and_large_tool_diff_line() {
        // (a) 26,000 thought chunks (>4.4 MiB) + short answer -> succeeds
        let py_thoughts = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-p4a"}}), flush=True)
    elif method == "session/prompt":
        c = '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-p4a","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"reasoning step..."}}}}\n'
        sys.stdout.write(c * 26000)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-p4a","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"P4A_OK"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.stdout.flush()
        sys.exit(0)
"#;
        let (da, ba) = make_mock_acp_script("grok-p4a", py_thoughts);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let ra = adapter
            .chat(
                &ba,
                &ChatRequest {
                    bot_slug: "p4a".into(),
                    user_prompt: "think".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .expect("P4a: 26k thought chunks must succeed");
        assert_eq!(ra.text, "P4A_OK");
        let _ = fs::remove_dir_all(&da);

        // (b) 1.2 MiB tool diff line + short answer -> succeeds
        let py_diff = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-p4b"}}), flush=True)
    elif method == "session/prompt":
        diff = "+" * (1200 * 1024)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-p4b","update":{"sessionUpdate":"tool_call_update","content":{"text":diff}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-p4b","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"P4B_OK"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (db, bb) = make_mock_acp_script("grok-p4b", py_diff);
        let rb = adapter
            .chat(
                &bb,
                &ChatRequest {
                    bot_slug: "p4b".into(),
                    user_prompt: "diff".into(),
                    timeout_secs: Some(10),
                    ..Default::default()
                },
            )
            .expect("P4b: 1.2 MiB tool diff must succeed");
        assert_eq!(rb.text, "P4B_OK");
        let _ = fs::remove_dir_all(&db);
    }

    #[test]
    fn p5_acp_denied_coding_run_errors_even_with_prose_and_end_turn() {
        let py = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-p5"}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({"jsonrpc":"2.0","id":55,"method":"session/request_permission","params":{"tool":"write_file"}}), flush=True)
    elif mid == 55:
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-p5","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"I was not able to edit the file."}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (dir, bin) = make_mock_acp_script("grok-p5", py);
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();
        let err = adapter
            .coding(
                &bin,
                &CliCodingRequest {
                    system_prompt: String::new(),
                    user_prompt: "edit file".into(),
                    workspace: dir.clone(),
                    model: None,
                    thinking: ThinkingLevel::Auto,
                    timeout_secs: 5,
                    claude_config_dir: None,
                    profile_dir: None,
                    messages: None,
                    persistent_session: false,
                    resume_session_id: None,
                    resume_rules_preamble: None,
                    resume_recalled_context: None,
                    bot_slug: None,
                    space_slug: None,
                    jeo_bot_home: None,
                },
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("permission request was denied"),
            "P5 expected permission denied error, got: {err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn q4_prefix_inspector_fails_closed_for_critical_or_unverified_lines() {
        for kind in DISCARDABLE_ACP_SESSION_UPDATES {
            let line = format!(
                r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"{kind}","content":{{"text":"contains \"error\" \"result\" agent_message_chunk session/request_permission"}}}}}}}}"#
            );
            assert!(
                is_safe_discardable_acp_prefix(line.as_bytes()),
                "expected discardable for {kind}"
            );
        }
        // Truncated inside diff body after sessionUpdate is still safe.
        let truncated_diff = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","content":{"text":"+++++"#;
        assert!(is_safe_discardable_acp_prefix(truncated_diff.as_bytes()));

        // Critical / unverified lines MUST be rejected.
        for bad in [
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"hi"}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"content":{"text":"x"},"sessionUpdate":"agent_message_chunk"}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"tool":"write"}}"#,
            r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#,
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32000,"message":"boom"}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"content":{"text":"x"}}"#,
            r#"not-json-at-all"#,
        ] {
            assert!(
                !is_safe_discardable_acp_prefix(bad.as_bytes()),
                "expected reject for {bad}"
            );
        }
    }

    #[test]
    fn q4_acp_large_answer_and_oversized_critical_line_handling() {
        let adapter = GenericAcpAdapter::new(CliAgentKind::Grok).unwrap();

        // 1) Single 3 MiB agent_message_chunk returns full 3 MiB answer.
        let py_3m = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-3m"}}), flush=True)
    elif method == "session/prompt":
        big = "A" * (3 * 1024 * 1024)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-3m","update":{"sessionUpdate":"agent_message_chunk","content":{"text":big}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (d1, b1) = make_mock_acp_script("grok-q4-3m", py_3m);
        let r1 = adapter
            .chat(
                &b1,
                &ChatRequest {
                    bot_slug: "q4-3m".into(),
                    user_prompt: "big".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .expect("3 MiB answer chunk must succeed");
        assert_eq!(r1.text.len(), 3 * 1024 * 1024);
        assert!(r1.text.bytes().all(|b| b == b'A'));
        let _ = fs::remove_dir_all(&d1);

        // 2) 3 MiB agent_message_chunk + TAIL returns full 3 MiB + TAIL.
        let py_3m_tail = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-3mt"}}), flush=True)
    elif method == "session/prompt":
        big = "B" * (3 * 1024 * 1024)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-3mt","update":{"sessionUpdate":"agent_message_chunk","content":{"text":big}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-3mt","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"TAIL"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (d2, b2) = make_mock_acp_script("grok-q4-3mt", py_3m_tail);
        let r2 = adapter
            .chat(
                &b2,
                &ChatRequest {
                    bot_slug: "q4-3mt".into(),
                    user_prompt: "big tail".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .expect("3 MiB + TAIL must succeed");
        assert_eq!(r2.text.len(), 3 * 1024 * 1024 + 4);
        assert!(r2.text.ends_with("TAIL"));
        let _ = fs::remove_dir_all(&d2);

        // 3) 6 MiB agent_message_chunk errors cleanly (never empty exit 0).
        let py_6m_ans = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-6ma"}}), flush=True)
    elif method == "session/prompt":
        big = "C" * (6 * 1024 * 1024)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-6ma","update":{"sessionUpdate":"agent_message_chunk","content":{"text":big}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (d3, b3) = make_mock_acp_script("grok-q4-6ma", py_6m_ans);
        let e3 = adapter
            .chat(
                &b3,
                &ChatRequest {
                    bot_slug: "q4-6ma".into(),
                    user_prompt: "6m ans".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            e3.to_string().contains("exceeded") && e3.to_string().contains("parse limit"),
            "expected oversized critical message error, got: {e3}"
        );
        let _ = fs::remove_dir_all(&d3);

        // 4) 6 MiB session/request_permission errors cleanly (never silent drop/hang).
        let py_6m_perm = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-6mp"}}), flush=True)
    elif method == "session/prompt":
        big = "D" * (6 * 1024 * 1024)
        print(json.dumps({"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{"tool":"write","detail":big}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (d4, b4) = make_mock_acp_script("grok-q4-6mp", py_6m_perm);
        let e4 = adapter
            .chat(
                &b4,
                &ChatRequest {
                    bot_slug: "q4-6mp".into(),
                    user_prompt: "6m perm".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            e4.to_string().contains("exceeded") && e4.to_string().contains("parse limit"),
            "expected oversized permission error, got: {e4}"
        );
        let _ = fs::remove_dir_all(&d4);

        // 5) 6 MiB tool_call_update + short answer succeeds!
        let py_6m_tool = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line.strip())
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-6mt"}}), flush=True)
    elif method == "session/prompt":
        big = "+" * (6 * 1024 * 1024)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-6mt","update":{"sessionUpdate":"tool_call_update","content":{"text":big}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-6mt","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"Q4_TOOL_OK"}}}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}}), flush=True)
        sys.exit(0)
"#;
        let (d5, b5) = make_mock_acp_script("grok-q4-6mt", py_6m_tool);
        let r5 = adapter
            .chat(
                &b5,
                &ChatRequest {
                    bot_slug: "q4-6mt".into(),
                    user_prompt: "6m tool".into(),
                    timeout_secs: Some(15),
                    ..Default::default()
                },
            )
            .expect("6 MiB tool_call_update must be discarded cleanly");
        assert_eq!(r5.text, "Q4_TOOL_OK");
        let _ = fs::remove_dir_all(&d5);
    }
}
