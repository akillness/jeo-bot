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
    classify_cooldown_trigger_error, is_retryable_cli_error_raw, run_cli_bounded, AiError,
    ChatRequest, ChatResponse, PrivatePromptFile, ProviderKind, DEFAULT_CLI_TIMEOUT_SECS,
    MAX_CLI_TIMEOUT_SECS,
};
use jeo_bot_policy::validate_agent_model_id;
use jeo_bot_types::{
    AgentModelInfo, AgentRole, AgentSessionCapabilities, AuthSource, CliAgentKind, ForkMode,
    ModelSource, SteeringMode, ThinkingLevel,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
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
        // ACP session/update streaming text chunks
        if val.get("method").and_then(Value::as_str) == Some("session/update") {
            if let Some(txt) = val
                .get("params")
                .and_then(|p| p.get("update"))
                .and_then(|u| u.get("content"))
                .and_then(|c| c.get("text"))
                .and_then(Value::as_str)
            {
                chunks.push(txt.to_string());
            } else if let Some(txt) = val
                .get("params")
                .and_then(|p| p.get("text"))
                .and_then(Value::as_str)
            {
                chunks.push(txt.to_string());
            }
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
        || lower.contains("login required")
        || lower.contains("please sign in")
        || lower.contains("unauthenticated")
        || lower.contains("unauthorized")
}

struct AcpChildGuard {
    child: Child,
}

impl Drop for AcpChildGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let pgid = self.child.id();
            let _ = crate::signal_process_group(pgid, "TERM");
            for _ in 0..10 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(15));
            }
            let _ = crate::signal_process_group(pgid, "KILL");
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_acp_child(
    provider: &'static str,
    bin: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
) -> Result<AcpChildGuard, AiError> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env_clear()
        .envs(env)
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
    Ok(AcpChildGuard { child })
}

fn write_jsonrpc_line(stdin: &mut impl Write, val: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_string(val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    stdin.write_all(line.as_bytes())?;
    stdin.flush()
}

fn recv_jsonrpc_value(
    rx: &mpsc::Receiver<Option<String>>,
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
            Ok(Some(line)) => {
                let trimmed = line.trim();
                if !trimmed.starts_with('{') {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                    return Ok(Some(val));
                }
            }
            Ok(None) => return Ok(None),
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

fn reply_to_server_request(stdin: &mut impl Write, val: &Value) {
    let Some(req_id) = val.get("id").cloned() else {
        return;
    };
    let Some(method) = val.get("method").and_then(Value::as_str) else {
        return;
    };
    let resp = if method == "session/request_permission" {
        json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": { "outcome": { "outcome": "cancelled" } }
        })
    } else {
        json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": -32601, "message": format!("method not supported: {method}") }
        })
    };
    let _ = write_jsonrpc_line(stdin, &resp);
}

fn make_acp_error(provider: &'static str, msg: String) -> AiError {
    if is_not_authenticated_text(&msg) {
        AiError::NotAuthenticated {
            provider,
            message: msg,
        }
    } else {
        let retryable = classify_cooldown_trigger_error(&AiError::Cli {
            provider,
            message: msg.clone(),
            retryable: false,
        })
        .is_some()
            || is_retryable_cli_error_raw(&msg);
        AiError::Cli {
            provider,
            message: msg,
            retryable,
        }
    }
}

/// Fast bounded `initialize`-only handshake to dynamically reflect advertised ACP
/// capabilities (e.g. `fork`, `resume`, `compact`) in `AgentProbeResult` (S-L8).
fn run_acp_initialize_probe(
    spec: &'static AcpDialectSpec,
    bin: &str,
    env: &BTreeMap<String, String>,
) -> Option<AgentSessionCapabilities> {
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
    )
    .ok()?;
    let mut stdin = guard.child.stdin.take()?;
    let stdout = guard.child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel::<Option<String>>(32);
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });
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
    write_jsonrpc_line(&mut stdin, &init).ok()?;
    let deadline = Instant::now() + Duration::from_secs(AGENT_PROBE_TIMEOUT_SECS.min(2));
    while let Ok(Some(val)) = recv_jsonrpc_value(&rx, deadline, provider, AGENT_PROBE_TIMEOUT_SECS)
    {
        if val.get("method").is_some() && val.get("id").is_some() {
            reply_to_server_request(&mut stdin, &val);
            continue;
        }
        if rpc_id_matches(&val, 1) {
            if val.get("error").is_some() {
                return None;
            }
            let res = val.get("result")?;
            return Some(parse_acp_capabilities(spec.kind, res));
        }
    }
    None
}

/// True bidirectional line-delimited JSON-RPC 2.0 ACP session over stdio (S-H2):
/// 1. `initialize` -> waits for `id: 1`, parses `agentCapabilities`
/// 2. `session/new` -> waits for `id: 2`, requires non-empty `result.sessionId`
/// 3. `session/prompt` (with `sessionId`) -> loops collecting `session/update` chunks,
///    safely replies `cancelled` to `session/request_permission`, and ALWAYS propagates
///    JSON-RPC errors even if partial text chunks already arrived.
#[allow(clippy::too_many_arguments)]
fn run_acp_jsonrpc_session(
    provider: &'static str,
    kind: CliAgentKind,
    bin: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    model: Option<&str>,
    prompt: &str,
    fallback_model: &str,
    timeout_secs: u64,
) -> Result<(String, String, i32), AiError> {
    let deadline =
        Instant::now() + Duration::from_secs(timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS));
    let mut guard = spawn_acp_child(provider, bin, args, env, cwd)?;
    let mut stdin = guard.child.stdin.take().ok_or_else(|| AiError::Cli {
        provider,
        message: "ACP child stdin pipe unavailable".to_string(),
        retryable: false,
    })?;
    let stdout = guard.child.stdout.take().ok_or_else(|| AiError::Cli {
        provider,
        message: "ACP child stdout pipe unavailable".to_string(),
        retryable: false,
    })?;
    let stderr_opt = guard.child.stderr.take();
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(s) = stderr_opt {
            use std::io::Read;
            let _ = s.take(65_536).read_to_end(&mut buf);
        }
        buf
    });
    let (tx, rx) = mpsc::sync_channel::<Option<String>>(256);
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });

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
    write_jsonrpc_line(&mut stdin, &init).map_err(|e| AiError::Cli {
        provider,
        message: format!("ACP initialize write failed: {e}"),
        retryable: false,
    })?;
    loop {
        let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
            drop(guard);
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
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
            reply_to_server_request(&mut stdin, &val);
            continue;
        }
        if rpc_id_matches(&val, 1) {
            if let Some(err_msg) = extract_rpc_error_message(&val) {
                return Err(make_acp_error(provider, err_msg));
            }
            break;
        }
    }

    // Step 2: session/new
    let cwd_str = cwd
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());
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
    write_jsonrpc_line(&mut stdin, &session_new).map_err(|e| AiError::Cli {
        provider,
        message: format!("ACP session/new write failed: {e}"),
        retryable: false,
    })?;
    let mut served_model: Option<String> = None;
    let session_id = loop {
        let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
            drop(guard);
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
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
            reply_to_server_request(&mut stdin, &val);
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
    };

    // Step 3: session/prompt carrying the sessionId returned by session/new
    let session_prompt = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "session/prompt",
        "params": {
            "sessionId": session_id,
            "agent": kind.as_str(),
            "prompt": [{ "type": "text", "text": prompt }]
        }
    });
    write_jsonrpc_line(&mut stdin, &session_prompt).map_err(|e| AiError::Cli {
        provider,
        message: format!("ACP session/prompt write failed: {e}"),
        retryable: false,
    })?;

    // Step 4: stream updates, handle permission requests safely, require final id=3 result
    let mut chunks = Vec::new();
    let mut result_text: Option<String> = None;
    loop {
        let Some(val) = recv_jsonrpc_value(&rx, deadline, provider, timeout_secs)? else {
            drop(guard);
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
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
        if let Some(method) = val.get("method").and_then(Value::as_str) {
            if val.get("id").is_some() {
                reply_to_server_request(&mut stdin, &val);
                continue;
            }
            if method == "session/update" {
                if let Some(txt) = val
                    .get("params")
                    .and_then(|p| p.get("update"))
                    .and_then(|u| u.get("content"))
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str)
                {
                    chunks.push(txt.to_string());
                } else if let Some(txt) = val
                    .get("params")
                    .and_then(|p| p.get("text"))
                    .and_then(Value::as_str)
                {
                    chunks.push(txt.to_string());
                }
            }
            continue;
        }
        if rpc_id_matches(&val, 3) {
            // ALWAYS propagate JSON-RPC error even after partial streaming text arrived!
            if let Some(err_msg) = extract_rpc_error_message(&val) {
                return Err(make_acp_error(provider, err_msg));
            }
            if let Some(res) = val.get("result") {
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

    drop(stdin);
    let text = if !chunks.is_empty() {
        sanitize_output(&chunks.join(""))
    } else if let Some(txt) = result_text {
        sanitize_output(&txt)
    } else {
        String::new()
    };
    let final_model = served_model.unwrap_or_else(|| fallback_model.to_string());
    let exit_code = guard
        .child
        .try_wait()
        .ok()
        .flatten()
        .and_then(|s| s.code())
        .unwrap_or(0);
    drop(guard);
    let _ = stderr_handle.join();
    Ok((text, final_model, exit_code))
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
        } else if self.spec.kind == CliAgentKind::Kimi {
            // S-H2: Kimi CLI exposes no `auth status` or `models` subcommand; assume ready when
            // installed and surface auth errors cleanly during session start.
            (
                true,
                Some("acp:jsonrpc_stdio".to_string()),
                Some("auth checked at ACP session start (kimi has no auth status subcommand)"),
            )
        } else {
            (false, None, None)
        };

        let capabilities_override =
            if logged_in && self.spec.transport == AcpTransport::JsonRpcStdio {
                run_acp_initialize_probe(self.spec, bin, &env)
            } else {
                None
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
        let prompt = compose_cli_prompt(&req.system_prompt, &req.user_prompt);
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
        let (text, served_model) = match self.spec.transport {
            AcpTransport::JsonRpcStdio => {
                let (t, m, _) = run_acp_jsonrpc_session(
                    provider,
                    self.spec.kind,
                    bin,
                    &args,
                    &env,
                    cwd,
                    model.as_deref(),
                    &prompt,
                    fallback_model,
                    timeout_secs,
                )?;
                (t, m)
            }
            AcpTransport::CliFlag => {
                let _prompt_file_guard = if let Some(pflag) = self.spec.prompt_file_flag {
                    if !req.system_prompt.trim().is_empty() {
                        let pf = PrivatePromptFile::create(&req.system_prompt)?;
                        args.push(pflag.to_string());
                        args.push(pf.path().to_string_lossy().into_owned());
                        Some(pf)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let safe_user = if req.user_prompt.starts_with('-') {
                    format!("Prompt:\n{}", req.user_prompt)
                } else {
                    req.user_prompt.clone()
                };
                args.push("--".to_string());
                args.push(safe_user);
                let out = run_cli_bounded(provider, bin, &args, &env, cwd, None, timeout_secs)?;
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
                (t, m)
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
        let prompt = compose_cli_prompt(&req.system_prompt, &req.user_prompt);
        let _pf_guard = if self.spec.transport == AcpTransport::CliFlag
            && self.spec.prompt_file_flag.is_some()
            && !req.system_prompt.trim().is_empty()
        {
            Some(PrivatePromptFile::create(&req.system_prompt)?)
        } else {
            None
        };
        let (args, uses_stdin) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            if _pf_guard.is_some() {
                &req.user_prompt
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
        let (output, served_model, exit_code) = if uses_stdin {
            run_acp_jsonrpc_session(
                provider,
                self.spec.kind,
                bin,
                &args,
                &env,
                Some(&req.workspace),
                model.as_deref(),
                &prompt,
                fallback_model,
                timeout_secs,
            )?
        } else {
            let out = run_cli_bounded(
                provider,
                bin,
                &args,
                &env,
                Some(&req.workspace),
                None,
                timeout_secs,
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
            (o, m, out.status.code().unwrap_or(0))
        };
        let latency_ms = start.elapsed().as_millis() as u64;
        Ok(CliCodingOutput {
            model: served_model,
            output,
            exit_code,
            latency_ms,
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
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"update":{"content":{"text":"partial-"}}}}), flush=True)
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
            "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"text\":\"half\"}}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"error\":{\"message\":\"rpc fail\"}}",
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
        let probe = adapter.probe(bin.to_str().unwrap(), None);
        assert!(probe.installed && probe.cli_session_logged_in);
        let logged = fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !logged.contains("auth status"),
            "kimi called auth status: {logged}"
        );
        assert!(!logged.contains("models"), "kimi called models: {logged}");
        let _ = fs::remove_dir_all(&dir);
    }
}
