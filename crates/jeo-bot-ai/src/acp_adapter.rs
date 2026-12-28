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
    is_retryable_cli_error_raw, run_cli_bounded, AiError, ChatRequest, ChatResponse,
    PrivatePromptFile, ProviderKind, DEFAULT_CLI_TIMEOUT_SECS, MAX_CLI_TIMEOUT_SECS,
};
use jeo_bot_policy::validate_agent_model_id;
use jeo_bot_types::{
    AgentModelInfo, AgentRole, AuthSource, CliAgentKind, ModelSource, ThinkingLevel,
};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;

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
        auth_status_args: &["auth", "status"],
        models_args: &["models"],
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
    if let Some(err_msg) = saw_error {
        return (
            sanitize_output(&err_msg),
            served_model.unwrap_or_else(|| fallback_model.to_string()),
            true,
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

        let (logged_in, auth_method) = if !self.spec.auth_status_args.is_empty() {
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
                    )
                }
                Err(_) => (false, None),
            }
        } else {
            (false, None)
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
            supports_model_discovery: true,
            auth_note: Some(format!("ACP transport: {}", self.spec.transport.as_str())),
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

        let _prompt_file_guard: Option<PrivatePromptFile>;
        let stdin_payload: Vec<u8>;
        match self.spec.transport {
            AcpTransport::JsonRpcStdio => {
                _prompt_file_guard = None;
                stdin_payload =
                    build_acp_jsonrpc_stdin(self.spec.kind, model.as_deref(), cwd, &prompt);
            }
            AcpTransport::CliFlag => {
                if let Some(pflag) = self.spec.prompt_file_flag {
                    if !req.system_prompt.trim().is_empty() {
                        let pf = PrivatePromptFile::create(&req.system_prompt)?;
                        args.push(pflag.to_string());
                        args.push(pf.path().to_string_lossy().into_owned());
                        _prompt_file_guard = Some(pf);
                    } else {
                        _prompt_file_guard = None;
                    }
                } else {
                    _prompt_file_guard = None;
                }
                let safe_user = if req.user_prompt.starts_with('-') {
                    format!("Prompt:\n{}", req.user_prompt)
                } else {
                    req.user_prompt.clone()
                };
                args.push("--".to_string());
                args.push(safe_user);
                stdin_payload = Vec::new();
            }
        }

        let out = run_cli_bounded(
            provider,
            bin,
            &args,
            &env,
            cwd,
            if stdin_payload.is_empty() {
                None
            } else {
                Some(&stdin_payload)
            },
            timeout_secs,
        )?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let fallback_model = model.as_deref().unwrap_or(self.spec.default_model);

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

        let (text, served_model, is_rpc_err) = parse_acp_output(&stdout, fallback_model);
        if is_rpc_err {
            if is_not_authenticated_text(&text) {
                return Err(AiError::NotAuthenticated {
                    provider,
                    message: text,
                });
            }
            let retryable = is_retryable_cli_error_raw(&text);
            return Err(AiError::Cli {
                provider,
                message: text,
                retryable,
            });
        }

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
        let stdin_bytes = if uses_stdin {
            Some(build_acp_jsonrpc_stdin(
                self.spec.kind,
                model.as_deref(),
                Some(&req.workspace),
                &prompt,
            ))
        } else {
            None
        };
        let start = Instant::now();
        let out = run_cli_bounded(
            provider,
            bin,
            &args,
            &env,
            Some(&req.workspace),
            stdin_bytes.as_deref(),
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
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
        let fallback_model = model.as_deref().unwrap_or(self.spec.default_model);
        let (output, served_model, is_rpc_err) = parse_acp_output(&stdout, fallback_model);
        if is_rpc_err {
            return Err(AiError::Cli {
                provider,
                message: output,
                retryable: false,
            });
        }
        Ok(CliCodingOutput {
            model: served_model,
            output,
            exit_code: out.status.code().unwrap_or(0),
            latency_ms,
        })
    }
}
