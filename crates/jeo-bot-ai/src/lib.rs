#![forbid(unsafe_code)]

pub mod cli_agents;
mod control;
mod history;
pub mod orca_bridge;
mod process_tree;
pub mod router;
mod toolless;
pub use cli_agents::*;
pub(crate) use control::{send_json_controlled, RunLimits};
pub use control::{CancelToken, RunControl};
pub use history::prompt_with_history;
pub use orca_bridge::*;
pub use router::*;
pub(crate) use toolless::ensure_chat_provider_allowed;
pub use toolless::{agent_has_toolless_chat, chat_provider_allowed, provider_has_toolless_chat};

use jeo_bot_policy::{
    build_bot_child_env, default_api_key_env_for_provider, redact_secrets,
    validate_provider_base_url,
};
#[cfg(any(test, feature = "test-loopback"))]
use jeo_bot_policy::{is_exact_loopback_host, parse_http_url_host};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, AccessMode, AgentRole, CliAgentKind,
    PromptBudgetStats, RequestOrigin, RouterExecutionTrace, RouterProfile, TaskProgressSignal,
    ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::str::FromStr;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const DEFAULT_HTTP_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_CLI_TIMEOUT_SECS: u64 = 120;
pub const MAX_CLI_TIMEOUT_SECS: u64 = 600;
pub const PROBE_CLI_TIMEOUT_SECS: u64 = 5;
pub const MAX_CLI_OUTPUT_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_CLAUDE_BIN: &str = "claude";
const CLI_POLL_INTERVAL_MS: u64 = 25;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    #[default]
    Mock,
    Anthropic,
    #[serde(rename = "claude-cli")]
    ClaudeCli,
    #[serde(rename = "agy-cli")]
    AgyCli,
    #[serde(rename = "codex-cli")]
    CodexCli,
    #[serde(rename = "jeo-cli")]
    JeoCli,
    #[serde(rename = "gemini-cli")]
    GeminiCli,
    #[serde(rename = "opencode-cli")]
    OpenCodeCli,
    #[serde(rename = "pi-cli")]
    PiCli,
    #[serde(rename = "kimi-cli")]
    KimiCli,
    OpenAi,
    Gemini,
    OpenRouter,
    Ollama,
    #[serde(rename = "llama-cpp")]
    LlamaCpp,
    #[serde(rename = "vllm")]
    Vllm,
    Router,
}

impl ProviderKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::Anthropic => "anthropic",
            Self::ClaudeCli => "claude-cli",
            Self::AgyCli => "agy-cli",
            Self::CodexCli => "codex-cli",
            Self::JeoCli => "jeo-cli",
            Self::GeminiCli => "gemini-cli",
            Self::OpenCodeCli => "opencode-cli",
            Self::PiCli => "pi-cli",
            Self::KimiCli => "kimi-cli",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::OpenRouter => "openrouter",
            Self::Ollama => "ollama",
            Self::LlamaCpp => "llama-cpp",
            Self::Vllm => "vllm",
            Self::Router => "router",
        }
    }

    pub const fn cli_agent(self) -> Option<CliAgentKind> {
        match self {
            Self::AgyCli => Some(CliAgentKind::Agy),
            Self::ClaudeCli => Some(CliAgentKind::Claude),
            Self::CodexCli => Some(CliAgentKind::Codex),
            Self::JeoCli => Some(CliAgentKind::Jeo),
            Self::GeminiCli => Some(CliAgentKind::Gemini),
            Self::OpenCodeCli => Some(CliAgentKind::OpenCode),
            Self::PiCli => Some(CliAgentKind::Pi),
            Self::KimiCli => Some(CliAgentKind::Kimi),
            _ => None,
        }
    }

    pub const fn from_cli_agent(kind: CliAgentKind) -> Self {
        match kind {
            CliAgentKind::Agy => Self::AgyCli,
            CliAgentKind::Claude => Self::ClaudeCli,
            CliAgentKind::Codex => Self::CodexCli,
            CliAgentKind::Jeo => Self::JeoCli,
            CliAgentKind::Gemini => Self::GeminiCli,
            CliAgentKind::OpenCode => Self::OpenCodeCli,
            CliAgentKind::Pi => Self::PiCli,
            CliAgentKind::Kimi => Self::KimiCli,
        }
    }
}

impl FromStr for ProviderKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mock" | "dry-run" | "offline" => Ok(Self::Mock),
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "claude-cli" | "claude-code" | "claude_cli" | "claude_code" => Ok(Self::ClaudeCli),
            "agy" | "agy-cli" | "antigravity" => Ok(Self::AgyCli),
            "codex-cli" | "codex_cli" => Ok(Self::CodexCli),
            "jeo" | "jeo-cli" | "jeo-code" | "jeo_cli" | "jeo_code" => Ok(Self::JeoCli),
            "gemini-cli" | "gemini_cli" => Ok(Self::GeminiCli),
            "opencode" | "opencode-cli" | "opencode_cli" => Ok(Self::OpenCodeCli),
            "pi" | "pi-cli" | "pi_cli" => Ok(Self::PiCli),
            "kimi" | "kimi-cli" | "kimi_cli" => Ok(Self::KimiCli),
            "openai" | "codex" | "openai-compat" => Ok(Self::OpenAi),
            "gemini" | "google" => Ok(Self::Gemini),
            "openrouter" => Ok(Self::OpenRouter),
            "ollama" | "local" => Ok(Self::Ollama),
            "llama-cpp" | "llamacpp" | "llama.cpp" | "llama_cpp" | "llama-server" => {
                Ok(Self::LlamaCpp)
            }
            "vllm" | "vllm-server" | "vllm_server" => Ok(Self::Vllm),
            "router" | "smart-router" | "auto" => Ok(Self::Router),
            other => {
                let _ = other;
                Err("unknown provider (expected: mock, anthropic, claude-cli, agy-cli, codex-cli, jeo-cli, gemini-cli, opencode-cli, pi-cli, kimi-cli, openai, gemini, openrouter, ollama, llama-cpp, vllm, router)".to_string())
            }
        }
    }
}

#[derive(Debug, Error)]
pub enum AiError {
    #[error("missing API key env var '{0}' for provider '{1}'")]
    MissingApiKey(&'static str, &'static str),
    /// No sign-in, API key or local model at all. Holds the bot that was asked. Every text the
    /// owner sees starts with the same words; the Web UI recognizes them.
    #[error("no AI is connected, so there is no answer. Connect one with `jbs login` (sign in, API key or local model) or in the Web UI under Settings > AI accounts. `jbs provider list` shows what is ready.")]
    NoProviderConfigured(String),
    /// No route of `router.json` can answer, but this provider could. The Web UI recognizes the
    /// words here as well.
    #[error("the router does not use {0}, which is connected, and nothing else can answer. To use it, run `jbs provider select {0}`, or open Settings > AI accounts in the Web UI.")]
    NotRouted(&'static str),
    #[error("http error from provider '{provider}': {message}")]
    Http {
        provider: &'static str,
        message: String,
    },
    #[error("http {status} from provider '{provider}': {message}")]
    HttpStatus {
        provider: &'static str,
        status: u16,
        message: String,
        context_overflow: bool,
    },
    #[error("cli error from provider '{provider}': {message}")]
    Cli {
        provider: &'static str,
        message: String,
        retryable: bool,
    },
    #[error("cli agent '{provider}' is not installed: {message}")]
    NotInstalled {
        provider: &'static str,
        message: String,
    },
    #[error("cli agent '{provider}' is not authenticated: {message}")]
    NotAuthenticated {
        provider: &'static str,
        message: String,
    },
    #[error("timeout from provider '{provider}' after {timeout_secs}s")]
    Timeout {
        provider: &'static str,
        timeout_secs: u64,
    },
    /// The owner cancelled the run. Never retried and never held against the provider.
    #[error("the run was cancelled; the call to provider '{provider}' was stopped")]
    Cancelled { provider: &'static str },
    /// The prompt comes from somebody who may only reach adapters without tools.
    #[error("'{provider}' cannot answer this request: {message}")]
    ToollessChatRequired {
        provider: &'static str,
        message: String,
    },
    #[error("unexpected response from provider '{provider}': {message}")]
    BadResponse {
        provider: &'static str,
        message: String,
    },
    #[error("router error: {0}")]
    Router(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeCliStatus {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub logged_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    #[serde(default)]
    pub supports_effort: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatRequest {
    pub bot_slug: String,
    pub system_prompt: String,
    pub user_prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderKind>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub mock_replies: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_config_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messages: Option<Vec<ChatMessage>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_profile: Option<RouterProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<ThinkingLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_role: Option<AgentRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_account: Option<String>,
    #[serde(default)]
    pub require_agent_login_even_in_dry_run: bool,
    /// Who wrote the prompt; decides whether CLI agents with tools may answer it.
    #[serde(default)]
    pub origin: RequestOrigin,
    /// Access mode of the bot, when the request belongs to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_mode: Option<AccessMode>,
    #[serde(skip)]
    pub progress_tx: Option<mpsc::Sender<TaskProgressSignal>>,
    /// Cancellation and deadline of the whole call.
    #[serde(skip)]
    pub control: RunControl,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatResponse {
    pub provider: ProviderKind,
    pub model: String,
    pub text: String,
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<PromptBudgetStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_trace: Option<RouterExecutionTrace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_note: Option<String>,
}

pub fn is_openai_reasoning_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(lower.as_str());
    if name.starts_with("gpt-5-chat") {
        return false;
    }
    for prefix in ["o1", "o3", "o4", "gpt-5"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty()
                || rest.starts_with('-')
                || rest.starts_with('.')
                || rest.starts_with('_')
            {
                return true;
            }
        }
    }
    name.starts_with("codex-") || name == "codex-mini"
}

/// Returns `true` only for explicitly older Anthropic Claude models (3.7 and 4.0–4.5)
/// that accept legacy `thinking: { type: "enabled", budget_tokens }`.
/// Current models (4.6+, Opus 4.7+, Sonnet 5+, Haiku 5.5+, Fable 5+, etc.) use
/// adaptive thinking with `output_config: { effort }`.
pub fn is_legacy_anthropic_budget_model(model: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    m.starts_with("claude-3-7-")
        || m.starts_with("claude-3.7-")
        || m.starts_with("claude-sonnet-4-2025")
        || m.starts_with("claude-opus-4-2025")
        || m.starts_with("claude-sonnet-4-0")
        || m.starts_with("claude-sonnet-4.0")
        || m.starts_with("claude-opus-4-0")
        || m.starts_with("claude-opus-4.0")
        || m.starts_with("claude-opus-4-1")
        || m.starts_with("claude-opus-4.1")
        || m.starts_with("claude-sonnet-4-5")
        || m.starts_with("claude-sonnet-4.5")
        || m.starts_with("claude-opus-4-5")
        || m.starts_with("claude-opus-4.5")
        || m.starts_with("claude-haiku-4-5")
        || m.starts_with("claude-haiku-4.5")
        || m == "claude-sonnet-4"
        || m == "claude-opus-4"
}

/// Returns `true` for Anthropic models that think by default when `thinking` is omitted
/// (Opus 5+, Sonnet 5+, Haiku 5.5+, Fable 5+).
pub fn is_anthropic_default_thinking_model(model: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    let parse_ver = |rest: &str| -> Option<(u32, u32)> {
        let mut parts = rest.split(['-', '.']);
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap_or(0);
        Some((major, minor))
    };
    if let Some(rest) = m.strip_prefix("claude-opus-") {
        return parse_ver(rest).is_some_and(|(maj, _)| maj >= 5);
    }
    if let Some(rest) = m.strip_prefix("claude-sonnet-") {
        return parse_ver(rest).is_some_and(|(maj, _)| maj >= 5);
    }
    if let Some(rest) = m.strip_prefix("claude-fable-") {
        return parse_ver(rest).is_some_and(|(maj, _)| maj >= 5);
    }
    if let Some(rest) = m.strip_prefix("claude-haiku-") {
        return parse_ver(rest).is_some_and(|(maj, min)| maj > 5 || (maj == 5 && min >= 5));
    }
    false
}

pub(crate) fn emit_progress(req: &ChatRequest, signal: TaskProgressSignal) {
    if let Some(ref tx) = req.progress_tx {
        let _ = tx.send(signal);
    }
}

#[derive(Debug, Clone)]
pub struct AiRouter {
    default_timeout_secs: u64,
    claude_bin: String,
    agent_bins: AgentBinaryOverrides,
    home: Option<BotHome>,
    #[cfg(any(test, feature = "test-loopback"))]
    test_loopback: bool,
    #[cfg(any(test, feature = "test-loopback"))]
    test_env: Option<BTreeMap<String, String>>,
}

impl Default for AiRouter {
    fn default() -> Self {
        Self::new()
    }
}

const STALE_PROMPT_FILE_MAX_AGE: Duration = Duration::from_secs(3600);
const MAX_SWEEP_PID_PROBES: usize = 32;

/// RAII `0600` temporary system prompt file stored inside a `0700` private dir.
/// Filenames embed the owning PID (`prompt-<pid>-<nonce>.txt`) and stale files
/// from older or exited runs are swept on creation. Removed automatically on
/// normal return, error, or timeout.
pub(crate) struct PrivatePromptFile {
    path: PathBuf,
}

fn resolve_prompt_tmp_dir(
    jeo_bot_home: Option<std::ffi::OsString>,
    user_home: Option<std::ffi::OsString>,
) -> PathBuf {
    if let Some(home) = jeo_bot_home.filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("tmp");
    }
    if let Some(home) = user_home.filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".jeo-bot").join("tmp");
    }
    std::env::temp_dir().join("jeo-bot-tmp")
}

/// `tmp` of the JeoBts home, for private files that live as long as one agent run. In a test
/// without an own `JEO_BOT_HOME` that is a temporary folder, not the user's home.
pub(crate) fn prompt_tmp_dir() -> PathBuf {
    let user_home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    resolve_prompt_tmp_dir(
        std::env::var_os("JEO_BOT_HOME"),
        user_home.filter(|_| !jeo_bot_store::is_test_program()),
    )
}

impl PrivatePromptFile {
    pub(crate) fn create(content: &str) -> Result<Self, AiError> {
        Self::create_in_dir(&prompt_tmp_dir(), content)
    }

    fn create_in_dir(dir: &Path, content: &str) -> Result<Self, AiError> {
        fs::create_dir_all(dir).map_err(|e| AiError::Cli {
            provider: "claude-cli",
            message: format!("failed to create private prompt dir: {e}"),
            retryable: false,
        })?;
        let meta = fs::symlink_metadata(dir).map_err(|e| AiError::Cli {
            provider: "claude-cli",
            message: format!("failed to inspect private prompt dir: {e}"),
            retryable: false,
        })?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(AiError::Cli {
                provider: "claude-cli",
                message: "private prompt dir must be a real directory (not a symlink)".to_string(),
                retryable: false,
            });
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        sweep_stale_prompt_files(dir, STALE_PROMPT_FILE_MAX_AGE);
        let mut rand_bytes = [0u8; 8];
        getrandom::getrandom(&mut rand_bytes).map_err(|e| AiError::Cli {
            provider: "claude-cli",
            message: format!("failed to generate temp prompt filename: {e}"),
            retryable: false,
        })?;
        let name = format!(
            "prompt-{}-{}.txt",
            std::process::id(),
            jeo_bot_policy::hex_encode(&rand_bytes)
        );
        let path = dir.join(name);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path).map_err(|e| AiError::Cli {
            provider: "claude-cli",
            message: format!("failed to create private prompt file: {e}"),
            retryable: false,
        })?;
        if let Err(e) = file
            .write_all(content.as_bytes())
            .and_then(|()| file.sync_all())
        {
            let _ = fs::remove_file(&path);
            return Err(AiError::Cli {
                provider: "claude-cli",
                message: format!("failed to write private prompt file: {e}"),
                retryable: false,
            });
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivatePromptFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn parse_prompt_file_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("prompt-")?.strip_suffix(".txt")?;
    let (pid_s, nonce) = rest.split_once('-')?;
    if nonce.is_empty() {
        return None;
    }
    pid_s.parse::<u32>().ok().filter(|p| *p > 0)
}

fn is_pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let proc_dir = Path::new("/proc");
        if proc_dir.is_dir() {
            return proc_dir.join(pid.to_string()).exists();
        }
        Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

fn sweep_stale_prompt_files(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let my_pid = std::process::id();
    let mut probed_pids = std::collections::BTreeMap::<u32, bool>::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.ends_with(".txt") || (!name.starts_with("prompt-") && !name.starts_with("sys-")) {
            continue;
        }
        let pid_opt = parse_prompt_file_pid(name);
        if pid_opt == Some(my_pid) {
            continue;
        }
        let expired = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if expired {
            let _ = fs::remove_file(&path);
            continue;
        }
        if let Some(pid) = pid_opt {
            let alive = if let Some(&cached) = probed_pids.get(&pid) {
                cached
            } else if probed_pids.len() < MAX_SWEEP_PID_PROBES {
                let is_alive = is_pid_alive(pid);
                probed_pids.insert(pid, is_alive);
                is_alive
            } else {
                true
            };
            if !alive {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

pub(crate) fn build_claude_args(
    use_safe_mode: bool,
    use_setting_sources: bool,
    use_prompt_file: bool,
    prompt_file: Option<&Path>,
    system_prompt: &str,
    requested_model: Option<&str>,
    effort: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["-p".to_string()];
    if use_safe_mode {
        args.push("--safe-mode".to_string());
    } else {
        args.push("--disable-slash-commands".to_string());
        args.push("--strict-mcp-config".to_string());
        if use_setting_sources {
            args.push("--setting-sources".to_string());
            args.push(String::new());
        }
    }
    args.extend(
        [
            "--no-session-persistence",
            "--permission-mode",
            "dontAsk",
            "--tools",
            "",
            "--output-format",
            "json",
        ]
        .into_iter()
        .map(str::to_string),
    );
    if let Some(model) = requested_model {
        args.push(format!("--model={model}"));
    }
    if let Some(eff) = effort {
        args.push("--effort".to_string());
        args.push(eff.to_string());
    }
    if !system_prompt.trim().is_empty() {
        if use_prompt_file {
            if let Some(path) = prompt_file {
                args.push("--system-prompt-file".to_string());
                args.push(path.to_string_lossy().to_string());
            }
        } else {
            args.push(format!("--system-prompt={system_prompt}"));
        }
    }
    args
}

impl AiRouter {
    pub fn new() -> Self {
        Self::with_claude_bin(DEFAULT_CLAUDE_BIN)
    }

    pub fn with_claude_bin(claude_bin: impl Into<String>) -> Self {
        Self::with_claude_bin_and_timeout(claude_bin, DEFAULT_HTTP_TIMEOUT_SECS)
    }

    pub fn with_timeout(timeout_secs: u64) -> Self {
        Self::with_claude_bin_and_timeout(DEFAULT_CLAUDE_BIN, timeout_secs)
    }

    pub fn with_claude_bin_and_timeout(claude_bin: impl Into<String>, timeout_secs: u64) -> Self {
        let cb = claude_bin.into();
        let clamped = timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS);
        let agent_bins = if cb == DEFAULT_CLAUDE_BIN {
            AgentBinaryOverrides::default()
        } else {
            AgentBinaryOverrides::default().with_bin(CliAgentKind::Claude, cb.clone())
        };
        Self {
            default_timeout_secs: clamped,
            claude_bin: cb,
            agent_bins,
            home: None,
            #[cfg(any(test, feature = "test-loopback"))]
            test_loopback: false,
            #[cfg(any(test, feature = "test-loopback"))]
            test_env: None,
        }
    }

    pub(crate) fn agent_for_duration(&self, base_url: &str, timeout: Duration) -> ureq::Agent {
        let allow_loopback = jeo_bot_policy::parse_http_url_host(base_url)
            .is_some_and(|(_, h, _)| jeo_bot_policy::is_exact_loopback_host(&h));
        #[cfg(any(test, feature = "test-loopback"))]
        let allow_loopback = allow_loopback || self.test_loopback;
        crate::router::build_ssrf_safe_agent(
            timeout.max(Duration::from_millis(100)),
            allow_loopback,
        )
    }

    pub fn agent_for_request(&self, base_url: &str, timeout_secs: Option<u64>) -> ureq::Agent {
        let clamped = timeout_secs
            .unwrap_or(self.default_timeout_secs)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        self.agent_for_duration(base_url, Duration::from_secs(clamped))
    }

    fn http_limits<'a>(&self, req: &'a ChatRequest) -> RunLimits<'a> {
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(self.default_timeout_secs)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        RunLimits::new(timeout_secs, &req.control)
    }

    pub fn with_home(mut self, home: BotHome) -> Self {
        self.home = Some(home);
        self
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_loopback(mut self, enabled: bool) -> Self {
        self.test_loopback = enabled;
        self
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.test_env = Some(env);
        self
    }

    fn read_env(&self, key: &str) -> Option<String> {
        #[cfg(any(test, feature = "test-loopback"))]
        if let Some(ref map) = self.test_env {
            return map
                .get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
        }
        std::env::var(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn verify_api_url(&self, provider: &str, url: &str) -> Result<(), AiError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.test_loopback {
            if validate_provider_base_url(provider, url).is_ok() {
                return Ok(());
            }
            if let Some((scheme, host, has_query)) = parse_http_url_host(url) {
                if !has_query && scheme == "http" && is_exact_loopback_host(&host) {
                    return Ok(());
                }
            }
            return Err(AiError::Router(format!(
                "test loopback rejected URL for provider '{provider}'"
            )));
        }
        validate_provider_base_url(provider, url).map_err(|e| AiError::Router(e.to_string()))
    }

    fn lookup_matching_route_overrides(
        &self,
        provider: &str,
        requested_model: Option<&str>,
        fallback_model: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        let Some(cfg) = self
            .home
            .as_ref()
            .and_then(|h| h.load_router_config().ok().flatten())
        else {
            return (None, None);
        };
        let target_model = requested_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| fallback_model.map(str::trim).filter(|s| !s.is_empty()));
        let matched = if let Some(model) = target_model {
            cfg.routes
                .iter()
                .filter(|r| r.enabled && r.provider == provider && r.model == model)
                .min_by_key(|r| r.priority)
        } else {
            cfg.routes
                .iter()
                .filter(|r| r.enabled && r.provider == provider)
                .min_by_key(|r| r.priority)
        };
        matched
            .map(|r| (r.api_key_env.clone(), r.base_url.clone()))
            .unwrap_or((None, None))
    }

    fn resolve_direct_api_provider(
        &self,
        provider: &str,
        requested_model: Option<&str>,
    ) -> Result<(Option<String>, String, Option<String>), AiError> {
        let (_, _, cred_model) = self.resolve_api_provider_runtime(provider, None, None)?;
        let (route_key_env, route_base_url) =
            self.lookup_matching_route_overrides(provider, requested_model, cred_model.as_deref());
        self.resolve_api_provider_runtime(
            provider,
            route_key_env.as_deref(),
            route_base_url.as_deref(),
        )
    }

    /// Resolve API key, base URL, and optional default model for a direct provider call.
    /// Key precedence:
    /// 1. Explicit `explicit_api_key_env` env var (if set & non-empty)
    /// 2. Stored key (or custom `api_key_env`) in `$JEO_BOT_HOME/credentials.json` (if enabled)
    /// 3. Standard default env var (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`)
    pub fn resolve_api_provider_runtime(
        &self,
        provider: &str,
        explicit_api_key_env: Option<&str>,
        explicit_base_url: Option<&str>,
    ) -> Result<(Option<String>, String, Option<String>), AiError> {
        let cred_file = match self.home.as_ref() {
            Some(h) => Some(h.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?),
            None => None,
        };
        let cred_entry = cred_file
            .as_ref()
            .and_then(|f| f.providers.get(provider).cloned())
            .filter(|e| e.enabled);

        let env_base = match provider {
            "anthropic" => self.read_env("ANTHROPIC_BASE_URL"),
            "openai" => self.read_env("OPENAI_BASE_URL"),
            "ollama" => self
                .read_env("OLLAMA_HOST")
                .map(|h| normalize_ollama_host(&h)),
            "llama-cpp" => self
                .read_env("LLAMA_CPP_BASE_URL")
                .map(|u| normalize_openai_compat_base_url(&u)),
            "vllm" => self
                .read_env("VLLM_BASE_URL")
                .map(|u| normalize_openai_compat_base_url(&u)),
            _ => None,
        };
        let base_url = explicit_base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| match provider {
                "ollama" => normalize_ollama_host(s),
                "llama-cpp" | "vllm" => normalize_openai_compat_base_url(s),
                _ => s.to_string(),
            })
            .or_else(|| {
                cred_entry
                    .as_ref()
                    .and_then(|e| e.base_url.clone())
                    .map(|s| match provider {
                        "ollama" => normalize_ollama_host(&s),
                        "llama-cpp" | "vllm" => normalize_openai_compat_base_url(&s),
                        _ => s,
                    })
            })
            .or(env_base)
            .unwrap_or_else(|| api_provider_default_base_url(provider).to_string());

        let is_local_compat = matches!(provider, "llama-cpp" | "vllm");
        let is_remote_compat = is_local_compat
            && jeo_bot_policy::parse_http_url_host(&base_url)
                .is_some_and(|(_, h, _)| !jeo_bot_policy::is_exact_loopback_host(&h));
        let origin_matches_cred = !is_local_compat
            || cred_entry.as_ref().is_none_or(|entry| {
                jeo_bot_policy::base_url_origin_key(
                    api_provider_default_base_url(provider),
                    Some(&base_url),
                ) == jeo_bot_policy::base_url_origin_key(
                    api_provider_default_base_url(provider),
                    entry.base_url.as_deref(),
                )
            });

        if is_remote_compat {
            if let Some(env_name) = explicit_api_key_env
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !jeo_bot_policy::is_allowed_remote_env_var(provider, env_name) {
                    return Err(AiError::Router(format!(
                        "non-loopback {provider} endpoint cannot use env var '{env_name}'"
                    )));
                }
            }
            if let Some(env_name) = cred_entry
                .as_ref()
                .filter(|e| e.auth_source == jeo_bot_types::ApiAuthSource::EnvVar)
                .and_then(|e| e.api_key_env.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !jeo_bot_policy::is_allowed_remote_env_var(provider, env_name) {
                    return Err(AiError::Router(format!(
                        "non-loopback {provider} endpoint cannot use env var '{env_name}'"
                    )));
                }
            }
        }

        let key = if provider == "ollama"
            || (explicit_api_key_env.is_none()
                && cred_entry
                    .as_ref()
                    .is_some_and(|e| e.auth_source == jeo_bot_types::ApiAuthSource::Local))
        {
            None
        } else {
            // 1. Explicit route api_key_env
            explicit_api_key_env
                .and_then(|env_name| self.read_env(env_name))
                // 2. Secure local credentials.json stored key (only when origin matches) or entry api_key_env
                .or_else(|| {
                    cred_entry.as_ref().and_then(|entry| {
                        entry
                            .api_key
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && origin_matches_cred)
                            .map(str::to_string)
                            .or_else(|| {
                                entry
                                    .api_key_env
                                    .as_deref()
                                    .and_then(|env_name| self.read_env(env_name))
                            })
                    })
                })
                // 3. Standard default env var
                .or_else(|| {
                    default_api_key_env_for_provider(provider)
                        .and_then(|env_name| self.read_env(env_name))
                })
                .or_else(|| {
                    if provider == "gemini" {
                        self.read_env("GOOGLE_API_KEY")
                    } else {
                        None
                    }
                })
        };

        let default_model = cred_entry
            .as_ref()
            .map(|e| e.default_model.trim().to_string())
            .filter(|m| !m.is_empty());

        Ok((key, base_url, default_model))
    }

    pub fn is_ollama_reachable_for_auto(&self) -> Result<bool, AiError> {
        let (_, host, _) = self.resolve_api_provider_runtime("ollama", None, None)?;
        if self.verify_api_url("ollama", &host).is_err() {
            return Ok(false);
        }
        Ok(probe_ollama_reachable(&host, 250))
    }

    pub fn has_configured_local_api_provider(&self) -> Result<bool, AiError> {
        if self.has_configured_ollama()? {
            return Ok(true);
        }
        if self.read_env("LLAMA_CPP_BASE_URL").is_some() || self.read_env("VLLM_BASE_URL").is_some()
        {
            return Ok(true);
        }
        if let Some(ref home) = self.home {
            let file = home.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?;
            for name in ["llama-cpp", "vllm"] {
                if file.providers.get(name).is_some_and(|e| e.enabled) {
                    return Ok(true);
                }
            }
            if home.load_router_config().ok().flatten().is_some_and(|cfg| {
                cfg.routes
                    .iter()
                    .any(|r| r.enabled && matches!(r.provider.as_str(), "llama-cpp" | "vllm"))
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn first_reachable_local_api_provider_for_auto(
        &self,
    ) -> Result<Option<ProviderKind>, AiError> {
        if self.has_configured_ollama()? && self.is_ollama_reachable_for_auto()? {
            return Ok(Some(ProviderKind::Ollama));
        }
        let cred_file = match self.home.as_ref() {
            Some(h) => Some(h.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?),
            None => None,
        };
        let router_cfg = self
            .home
            .as_ref()
            .and_then(|h| h.load_router_config().ok().flatten());
        for (name, env_var, kind) in [
            ("llama-cpp", "LLAMA_CPP_BASE_URL", ProviderKind::LlamaCpp),
            ("vllm", "VLLM_BASE_URL", ProviderKind::Vllm),
        ] {
            let configured = self.read_env(env_var).is_some()
                || cred_file
                    .as_ref()
                    .and_then(|f| f.providers.get(name))
                    .is_some_and(|e| e.enabled)
                || router_cfg
                    .as_ref()
                    .is_some_and(|cfg| cfg.routes.iter().any(|r| r.enabled && r.provider == name));
            if !configured {
                continue;
            }
            let (key_opt, base, _) = self.resolve_direct_api_provider(name, None)?;
            if self.verify_api_url(name, &base).is_err() {
                continue;
            }
            let (ok, _) = probe_openai_compat_models(name, &base, key_opt.as_deref(), 250);
            if ok {
                return Ok(Some(kind));
            }
        }
        Ok(None)
    }

    pub fn has_any_ready_cloud_api_provider(&self) -> Result<bool, AiError> {
        if let Some(ref home) = self.home {
            let file = home.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?;
            for e in file.providers.values() {
                if !e.enabled || jeo_bot_types::is_local_api_provider(&e.provider) {
                    continue;
                }
                if e.has_stored_key()
                    || e.api_key_env
                        .as_deref()
                        .is_some_and(|v| self.read_env(v).is_some())
                {
                    return Ok(true);
                }
            }
        }
        Ok(self.read_env("ANTHROPIC_API_KEY").is_some()
            || self.read_env("OPENAI_API_KEY").is_some()
            || self.read_env("GEMINI_API_KEY").is_some()
            || self.read_env("GOOGLE_API_KEY").is_some()
            || self.read_env("OPENROUTER_API_KEY").is_some())
    }

    /// Every API provider with a key and every local server that was set up, whether or not
    /// `router.json` has a route for it.
    pub fn connected_api_providers(&self) -> Result<Vec<ProviderKind>, AiError> {
        let mut out = Vec::new();
        for kind in [
            ProviderKind::Anthropic,
            ProviderKind::OpenAi,
            ProviderKind::Gemini,
            ProviderKind::OpenRouter,
        ] {
            let (key, ..) = self.resolve_api_provider_runtime(kind.as_str(), None, None)?;
            if key.is_some() {
                out.push(kind);
            }
        }
        let creds = self.home.as_ref().map(|h| h.load_provider_credentials());
        let creds = creds.transpose().unwrap_or_default().unwrap_or_default();
        for (kind, env) in [
            (ProviderKind::Ollama, "OLLAMA_HOST"),
            (ProviderKind::LlamaCpp, "LLAMA_CPP_BASE_URL"),
            (ProviderKind::Vllm, "VLLM_BASE_URL"),
        ] {
            let saved = creds.providers.get(kind.as_str());
            if self.read_env(env).is_some() || saved.is_some_and(|e| e.enabled) {
                out.push(kind);
            }
        }
        Ok(out)
    }

    pub fn has_configured_ollama(&self) -> Result<bool, AiError> {
        if self.read_env("OLLAMA_HOST").is_some() {
            return Ok(true);
        }
        if let Some(ref home) = self.home {
            let file = home.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?;
            if file.providers.get("ollama").is_some_and(|e| e.enabled) {
                return Ok(true);
            }
            if home.load_router_config().ok().flatten().is_some_and(|cfg| {
                cfg.routes
                    .iter()
                    .any(|r| r.enabled && r.provider == "ollama")
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn has_any_ready_api_provider(&self) -> Result<bool, AiError> {
        if self.has_any_ready_cloud_api_provider()? {
            return Ok(true);
        }
        Ok(self
            .first_reachable_local_api_provider_for_auto()?
            .is_some())
    }

    pub fn has_any_configured_api_provider(&self) -> bool {
        self.has_any_ready_api_provider().unwrap_or(false)
    }

    pub fn resolve_provider_for_request(&self, req: &ChatRequest) -> Result<ProviderKind, AiError> {
        if req.dry_run {
            return Ok(ProviderKind::Mock);
        }
        if let Some(p) = req.provider {
            return Ok(p);
        }
        let mut local_configured: Vec<ProviderKind> = Vec::new();
        if let Some(ref home) = self.home {
            let file = home.load_provider_credentials().map_err(|e| {
                AiError::Router(format!(
                    "failed to load credentials.json: {}",
                    redact_secrets(&e.to_string()).text
                ))
            })?;
            for name in [
                "openai",
                "anthropic",
                "gemini",
                "openrouter",
                "ollama",
                "llama-cpp",
                "vllm",
            ] {
                if let Some(entry) = file.providers.get(name) {
                    if !entry.enabled {
                        continue;
                    }
                    if jeo_bot_types::is_local_api_provider(name) {
                        if let Ok(k) = ProviderKind::from_str(name) {
                            local_configured.push(k);
                        }
                        continue;
                    }
                    let ready = entry.has_stored_key()
                        || entry
                            .api_key_env
                            .as_deref()
                            .is_some_and(|v| self.read_env(v).is_some());
                    if ready {
                        return ProviderKind::from_str(name).map_err(AiError::Router);
                    }
                }
            }
        }
        if self.read_env("ANTHROPIC_API_KEY").is_some() {
            return Ok(ProviderKind::Anthropic);
        }
        if self.read_env("OPENAI_API_KEY").is_some() {
            return Ok(ProviderKind::OpenAi);
        }
        if self.read_env("GEMINI_API_KEY").is_some() || self.read_env("GOOGLE_API_KEY").is_some() {
            return Ok(ProviderKind::Gemini);
        }
        if self.read_env("OPENROUTER_API_KEY").is_some() {
            return Ok(ProviderKind::OpenRouter);
        }
        // N2: When a local/self-hosted provider is configured and no cloud provider was selected,
        // call it directly (or probe if multiple are configured) instead of silently falling back to Mock.
        if local_configured.len() == 1 {
            return Ok(local_configured[0]);
        }
        if local_configured.len() > 1 {
            for kind in &local_configured {
                let name = kind.as_str();
                if let Ok((key_opt, base, _)) = self.resolve_direct_api_provider(name, None) {
                    if self.verify_api_url(name, &base).is_err() {
                        continue;
                    }
                    let ok = if name == "ollama" {
                        probe_ollama_reachable(&base, crate::router::DEFAULT_LOCAL_PROBE_TIMEOUT_MS)
                    } else {
                        probe_openai_compat_models(
                            name,
                            &base,
                            key_opt.as_deref(),
                            crate::router::DEFAULT_LOCAL_PROBE_TIMEOUT_MS,
                        )
                        .0
                    };
                    if ok {
                        return Ok(*kind);
                    }
                }
            }
            return Ok(local_configured[0]);
        }
        if self.read_env("OLLAMA_HOST").is_some() {
            return Ok(ProviderKind::Ollama);
        }
        if self.read_env("LLAMA_CPP_BASE_URL").is_some() {
            return Ok(ProviderKind::LlamaCpp);
        }
        if self.read_env("VLLM_BASE_URL").is_some() {
            return Ok(ProviderKind::Vllm);
        }
        // Sample text is only for dry runs and for bots that ask for `mock` by name.
        Err(AiError::NoProviderConfigured(req.bot_slug.clone()))
    }

    fn effective_claude_bin(&self) -> String {
        crate::cli_agents::resolve_cli_agent_binary(
            CliAgentKind::Claude,
            (self.claude_bin != DEFAULT_CLAUDE_BIN).then_some(self.claude_bin.as_str()),
        )
    }

    pub fn with_agent_bins(mut self, bins: AgentBinaryOverrides) -> Self {
        if let Some(cb) = bins.bins.get(&CliAgentKind::Claude) {
            self.claude_bin = cb.clone();
        }
        self.agent_bins = bins;
        self
    }

    pub fn has_any_provider_env() -> bool {
        has_env("ANTHROPIC_API_KEY")
            || has_env("OPENAI_API_KEY")
            || has_env("GEMINI_API_KEY")
            || has_env("GOOGLE_API_KEY")
            || has_env("OPENROUTER_API_KEY")
            || has_env("OLLAMA_HOST")
            || has_env("LLAMA_CPP_BASE_URL")
            || has_env("VLLM_BASE_URL")
    }

    pub fn resolve_provider_checked(req: &ChatRequest) -> Result<ProviderKind, AiError> {
        Self::resolve_provider_checked_with_env(req, has_env)
    }

    pub fn resolve_provider_checked_with_env(
        req: &ChatRequest,
        check_env: fn(&str) -> bool,
    ) -> Result<ProviderKind, AiError> {
        if req.dry_run {
            return Ok(ProviderKind::Mock);
        }
        if let Some(p) = req.provider {
            return Ok(p);
        }
        if check_env("ANTHROPIC_API_KEY") {
            return Ok(ProviderKind::Anthropic);
        }
        if check_env("OPENAI_API_KEY") {
            return Ok(ProviderKind::OpenAi);
        }
        if check_env("GEMINI_API_KEY") || check_env("GOOGLE_API_KEY") {
            return Ok(ProviderKind::Gemini);
        }
        if check_env("OPENROUTER_API_KEY") {
            return Ok(ProviderKind::OpenRouter);
        }
        if check_env("OLLAMA_HOST") {
            return Ok(ProviderKind::Ollama);
        }
        if check_env("LLAMA_CPP_BASE_URL") {
            return Ok(ProviderKind::LlamaCpp);
        }
        if check_env("VLLM_BASE_URL") {
            return Ok(ProviderKind::Vllm);
        }
        // Sample text is only for dry runs and for bots that ask for `mock` by name.
        Err(AiError::NoProviderConfigured(req.bot_slug.clone()))
    }

    pub fn complete(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        if req.require_agent_login_even_in_dry_run {
            if let Some(kind) = req.provider.and_then(ProviderKind::cli_agent) {
                let st = AgentLoginManager::new(self.agent_bins.clone())
                    .probe_single_cached_for_preflight(
                        kind,
                        req.claude_config_dir.as_deref(),
                        req.profile_dir.as_deref(),
                    );
                if !st.logged_in {
                    let message = st.remediation.unwrap_or_else(|| {
                        format!(
                            "agent '{}' is not logged in; run `jbs auth login {}`",
                            kind.as_str(),
                            kind.as_str()
                        )
                    });
                    return Err(if !st.installed {
                        AiError::NotInstalled {
                            provider: kind.provider_name(),
                            message,
                        }
                    } else {
                        AiError::NotAuthenticated {
                            provider: kind.provider_name(),
                            message,
                        }
                    });
                }
            }
        }
        let provider = self.resolve_provider_for_request(req)?;
        match provider {
            ProviderKind::Mock => Ok(self.complete_mock(req)),
            ProviderKind::Anthropic => self.complete_anthropic(req),
            ProviderKind::ClaudeCli => self.complete_claude_cli(req),
            ProviderKind::AgyCli => {
                AgentLoginManager::new(self.agent_bins.clone()).execute_chat(CliAgentKind::Agy, req)
            }
            ProviderKind::CodexCli => AgentLoginManager::new(self.agent_bins.clone())
                .execute_chat(CliAgentKind::Codex, req),
            ProviderKind::JeoCli => {
                AgentLoginManager::new(self.agent_bins.clone()).execute_chat(CliAgentKind::Jeo, req)
            }
            ProviderKind::GeminiCli => AgentLoginManager::new(self.agent_bins.clone())
                .execute_chat(CliAgentKind::Gemini, req),
            ProviderKind::OpenCodeCli => AgentLoginManager::new(self.agent_bins.clone())
                .execute_chat(CliAgentKind::OpenCode, req),
            ProviderKind::PiCli => {
                AgentLoginManager::new(self.agent_bins.clone()).execute_chat(CliAgentKind::Pi, req)
            }
            ProviderKind::KimiCli => AgentLoginManager::new(self.agent_bins.clone())
                .execute_chat(CliAgentKind::Kimi, req),
            ProviderKind::OpenAi => self.complete_openai(req),
            ProviderKind::Gemini => self.complete_gemini(req),
            ProviderKind::OpenRouter => self.complete_openrouter(req),
            ProviderKind::Ollama => self.complete_ollama(req),
            ProviderKind::LlamaCpp => self.complete_llama_cpp(req),
            ProviderKind::Vllm => self.complete_vllm(req),
            ProviderKind::Router => Err(AiError::Router(
                "provider 'router' requires SmartRouterProvider with BotHome".to_string(),
            )),
        }
    }

    fn complete_mock(&self, req: &ChatRequest) -> ChatResponse {
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "mock-offline-v1".to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling mock ({model})"),
            },
        );
        let text = if let Some(custom) = req.mock_replies.get(&req.bot_slug) {
            custom.clone()
        } else {
            let preview: String = req.user_prompt.trim().chars().take(120).collect();
            format!("[dry-run:{}] acknowledged: {}", req.bot_slug, preview)
        };
        ChatResponse {
            provider: ProviderKind::Mock,
            model,
            text,
            dry_run: true,
            budget: None,
            router_trace: None,
            thinking_level: req.thinking.or(Some(ThinkingLevel::Auto)),
            thinking_note: None,
        }
    }

    fn complete_anthropic(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("anthropic", req.model.as_deref())?;
        let key = key_opt.ok_or(AiError::MissingApiKey("ANTHROPIC_API_KEY", "anthropic"))?;
        self.verify_api_url("anthropic", &base)?;
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model = cred_model;
        }
        let agent = self.agent_for_request(&base, req.timeout_secs);
        self.complete_anthropic_with_target(&agent, &eff_req, &base, &key)
    }

    pub(crate) fn complete_anthropic_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: &str,
    ) -> Result<ChatResponse, AiError> {
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/v1") {
            format!("{trimmed}/messages")
        } else {
            format!("{trimmed}/v1/messages")
        };
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "claude-sonnet-4-6".to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling anthropic ({model})"),
            },
        );
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let use_legacy_budget = is_legacy_anthropic_budget_model(&model);
        let mut effective_thinking = requested_thinking;
        let mut thinking_note: Option<String> = None;
        let mut active_budget: Option<u32> = None;
        let mut use_adaptive_effort: Option<&'static str> = None;
        if requested_thinking == ThinkingLevel::Off && is_anthropic_default_thinking_model(&model) {
            effective_thinking = ThinkingLevel::Auto;
            thinking_note = Some(format!(
                "model '{model}' thinks by default when thinking is omitted; cannot guarantee off (effective: auto)"
            ));
        }

        let max_tokens = match requested_thinking {
            ThinkingLevel::Auto | ThinkingLevel::Off => req.max_tokens.unwrap_or(1024),
            ThinkingLevel::Low
            | ThinkingLevel::Medium
            | ThinkingLevel::High
            | ThinkingLevel::Max
                if use_legacy_budget =>
            {
                let desired = match requested_thinking {
                    ThinkingLevel::Low => 1024u32,
                    ThinkingLevel::Medium => 4096,
                    ThinkingLevel::High => 10240,
                    ThinkingLevel::Max => 24576,
                    ThinkingLevel::Off | ThinkingLevel::Auto => unreachable!(),
                };
                match req.max_tokens {
                    None => {
                        active_budget = Some(desired);
                        desired.saturating_add(4096)
                    }
                    Some(mt) if mt <= 1024 => {
                        effective_thinking = ThinkingLevel::Off;
                        thinking_note = Some(format!(
                            "disabled anthropic thinking: max_tokens ({mt}) must exceed 1024"
                        ));
                        mt
                    }
                    Some(mt) => {
                        let clamped = desired.min(mt - 1);
                        if clamped < desired {
                            thinking_note = Some(format!(
                                "clamped anthropic thinking budget {desired} -> {clamped} for max_tokens {mt}"
                            ));
                        }
                        active_budget = Some(clamped);
                        mt
                    }
                }
            }
            ThinkingLevel::Low
            | ThinkingLevel::Medium
            | ThinkingLevel::High
            | ThinkingLevel::Max => {
                use_adaptive_effort = Some(requested_thinking.as_str());
                req.max_tokens.unwrap_or(8192)
            }
        };
        let messages_json = build_anthropic_messages(req);
        let mut body = json!({
            "model": model,
            "max_tokens": max_tokens,
            "messages": messages_json,
        });
        if !req.system_prompt.trim().is_empty() {
            body["system"] = json!(req.system_prompt);
        }
        if let Some(budget) = active_budget {
            body["thinking"] = json!({
                "type": "enabled",
                "budget_tokens": budget,
            });
        } else if let Some(effort) = use_adaptive_effort {
            body["thinking"] = json!({
                "type": "adaptive",
            });
            body["output_config"] = json!({
                "effort": effort,
            });
        } else if let Some(temp) = req.temperature {
            if temp.is_finite() {
                body["temperature"] = json!(temp);
            }
        }
        let http_req = agent
            .post(&url)
            .set("x-api-key", key)
            .set("anthropic-version", "2023-06-01")
            .set("content-type", "application/json");
        let parsed = send_json_controlled(
            "anthropic",
            http_req,
            body,
            Some(key),
            self.http_limits(req),
        )?;
        let text_parts: Vec<&str> = parsed["content"]
            .as_array()
            .map(|blocks| {
                blocks
                    .iter()
                    .filter(|b| b["type"].as_str() == Some("text"))
                    .filter_map(|b| b["text"].as_str())
                    .collect()
            })
            .unwrap_or_default();
        if text_parts.is_empty() {
            return Err(AiError::BadResponse {
                provider: "anthropic",
                message: "missing text block in content array".to_string(),
            });
        }
        let text = text_parts.join("\n");
        Ok(ChatResponse {
            provider: ProviderKind::Anthropic,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(effective_thinking),
            thinking_note,
        })
    }

    fn complete_claude_cli(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let requested_model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty());
        if let Some(model) = requested_model {
            if model.starts_with('-') || model.contains('\0') {
                return Err(AiError::Cli {
                    provider: "claude-cli",
                    message: "invalid model identifier".to_string(),
                    retryable: false,
                });
            }
        }
        let effective_claude_cfg = req
            .profile_dir
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| req.claude_config_dir.clone());
        let clean_env =
            build_claude_cli_env(effective_claude_cfg.as_deref()).map_err(|msg| AiError::Cli {
                provider: "claude-cli",
                message: msg,
                retryable: false,
            })?;
        let cwd = req
            .workspace
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_dir());
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);

        // Keep the system prompt out of process argv via a 0600 RAII temp file.
        let prompt_file_guard = if !req.system_prompt.trim().is_empty() {
            Some(PrivatePromptFile::create(&req.system_prompt)?)
        } else {
            None
        };
        let prompt_file_path = prompt_file_guard.as_ref().map(PrivatePromptFile::path);

        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!(
                    "calling claude-cli ({})",
                    requested_model.unwrap_or("default")
                ),
            },
        );
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let mut use_effort = matches!(
            requested_thinking,
            ThinkingLevel::Low | ThinkingLevel::Medium | ThinkingLevel::High | ThinkingLevel::Max
        );
        let mut thinking_level = if requested_thinking == ThinkingLevel::Off {
            Some(ThinkingLevel::Auto)
        } else {
            Some(requested_thinking)
        };
        let mut thinking_note: Option<String> = if requested_thinking == ThinkingLevel::Off {
            Some(
                "claude-cli cannot disable thinking via --effort; using CLI default (auto)"
                    .to_string(),
            )
        } else {
            None
        };

        let mut use_safe_mode = true;
        let mut use_setting_sources = true;
        let mut use_prompt_file = true;

        let stdin_prompt = build_claude_cli_stdin_prompt(req);
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let first_args = build_claude_args(
            use_safe_mode,
            use_setting_sources,
            use_prompt_file,
            prompt_file_path,
            &req.system_prompt,
            requested_model,
            if use_effort {
                Some(requested_thinking.as_str())
            } else {
                None
            },
        );
        let claude_bin = self.effective_claude_bin();
        let mut output = run_cli_controlled(
            "claude-cli",
            &claude_bin,
            &first_args,
            &clean_env,
            cwd,
            Some(stdin_prompt.as_bytes()),
            RunLimits::new(timeout_secs, &req.control),
        )?;

        for _ in 0..4 {
            if output.status.success() {
                break;
            }
            let stderr_lower = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
            let mut changed = false;
            if use_safe_mode
                && stderr_lower.contains("unknown option")
                && stderr_lower.contains("--safe-mode")
            {
                use_safe_mode = false;
                changed = true;
            } else if !use_safe_mode
                && use_setting_sources
                && stderr_lower.contains("unknown option")
                && stderr_lower.contains("--setting-sources")
            {
                use_setting_sources = false;
                changed = true;
            } else if use_prompt_file
                && stderr_lower.contains("unknown option")
                && stderr_lower.contains("--system-prompt-file")
            {
                if req.system_prompt.len() > 32 * 1024 {
                    return Err(AiError::Cli {
                        provider: "claude-cli",
                        message: "claude CLI lacks --system-prompt-file and system prompt exceeds 32 KiB argv fallback limit".to_string(),
                        retryable: false,
                    });
                }
                use_prompt_file = false;
                changed = true;
            } else if use_effort
                && stderr_lower.contains("--effort")
                && (stderr_lower.contains("unknown option")
                    || stderr_lower.contains("unrecognized")
                    || stderr_lower.contains("unexpected argument")
                    || stderr_lower.contains("invalid option"))
            {
                use_effort = false;
                thinking_level = Some(ThinkingLevel::Auto);
                thinking_note = Some(format!(
                    "claude-cli rejected --effort {}; retried without --effort (effective: auto)",
                    requested_thinking.as_str()
                ));
                changed = true;
            }
            if !changed {
                break;
            }
            if Instant::now() >= deadline {
                return Err(AiError::Timeout {
                    provider: "claude-cli",
                    timeout_secs,
                });
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs()
                .max(1);
            let retry_args = build_claude_args(
                use_safe_mode,
                use_setting_sources,
                use_prompt_file,
                prompt_file_path,
                &req.system_prompt,
                requested_model,
                if use_effort {
                    Some(requested_thinking.as_str())
                } else {
                    None
                },
            );
            output = run_cli_controlled(
                "claude-cli",
                &claude_bin,
                &retry_args,
                &clean_env,
                cwd,
                Some(stdin_prompt.as_bytes()),
                RunLimits::new(remaining, &req.control),
            )?;
        }
        drop(prompt_file_guard);

        if output.stdout_truncated || output.stderr_truncated {
            return Err(AiError::BadResponse {
                provider: "claude-cli",
                message: format!("CLI output exceeded {MAX_CLI_OUTPUT_BYTES} byte limit"),
            });
        }

        let stdout_str = String::from_utf8_lossy(&output.stdout);
        let stderr_str = String::from_utf8_lossy(&output.stderr);
        let trimmed_out = stdout_str.trim();

        if let Some(val) = parse_first_json_object(trimmed_out) {
            let is_err = val["is_error"].as_bool().unwrap_or(false);
            if is_err || !output.status.success() {
                let raw_err = val["result"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        let s = stderr_str.trim();
                        if s.is_empty() {
                            None
                        } else {
                            Some(s)
                        }
                    })
                    .unwrap_or("claude CLI exited with error");
                let retryable =
                    is_retryable_cli_error_raw(raw_err) || is_retryable_cli_error_raw(&stderr_str);
                if is_cli_auth_error_raw(raw_err) || is_cli_auth_error_raw(&stderr_str) {
                    AgentLoginManager::invalidate_cache();
                }
                return Err(AiError::Cli {
                    provider: "claude-cli",
                    message: redact_secrets(raw_err).text,
                    retryable,
                });
            }
            let text = val["result"]
                .as_str()
                .ok_or_else(|| AiError::BadResponse {
                    provider: "claude-cli",
                    message: "missing result field in JSON output".to_string(),
                })?
                .to_string();
            let model = val["modelUsage"]
                .as_object()
                .and_then(|map| map.keys().next().cloned())
                .or_else(|| requested_model.map(str::to_string))
                .unwrap_or_else(|| "claude-cli-default".to_string());
            return Ok(ChatResponse {
                provider: ProviderKind::ClaudeCli,
                model,
                text,
                dry_run: false,
                budget: None,
                router_trace: None,
                thinking_level,
                thinking_note,
            });
        }

        if output.status.success()
            && !trimmed_out.is_empty()
            && !trimmed_out.starts_with('{')
            && !trimmed_out.contains("{\"is_error\"")
        {
            return Ok(ChatResponse {
                provider: ProviderKind::ClaudeCli,
                model: requested_model
                    .map(str::to_string)
                    .unwrap_or_else(|| "claude-cli-default".to_string()),
                text: trimmed_out.to_string(),
                dry_run: false,
                budget: None,
                router_trace: None,
                thinking_level,
                thinking_note,
            });
        }

        let err_detail = if !stderr_str.trim().is_empty() {
            stderr_str.trim().to_string()
        } else if !trimmed_out.is_empty() {
            trimmed_out.to_string()
        } else {
            format!("claude CLI exited with status {}", output.status)
        };
        let retryable = is_retryable_cli_error_raw(&err_detail)
            || is_retryable_cli_error_raw(&stderr_str)
            || is_retryable_cli_error_raw(trimmed_out);
        if is_cli_auth_error_raw(&err_detail)
            || is_cli_auth_error_raw(&stderr_str)
            || is_cli_auth_error_raw(trimmed_out)
        {
            AgentLoginManager::invalidate_cache();
        }
        Err(AiError::Cli {
            provider: "claude-cli",
            message: redact_secrets(&err_detail).text,
            retryable,
        })
    }

    fn complete_openai(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("openai", req.model.as_deref())?;
        let key = key_opt.ok_or(AiError::MissingApiKey("OPENAI_API_KEY", "openai"))?;
        self.verify_api_url("openai", &base)?;
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model = cred_model;
        }
        let agent = self.agent_for_request(&base, req.timeout_secs);
        self.complete_openai_with_target(&agent, &eff_req, &base, &key)
    }

    pub(crate) fn complete_openai_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: &str,
    ) -> Result<ChatResponse, AiError> {
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/v1") {
            format!("{trimmed}/chat/completions")
        } else {
            format!("{trimmed}/v1/chat/completions")
        };
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling openai ({model})"),
            },
        );
        let reasoning_model = is_openai_reasoning_model(&model);
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let mut effective_thinking = requested_thinking;
        let mut thinking_note: Option<String> = None;
        let mut body = json!({
            "model": model,
            "messages": build_openai_messages(req),
        });
        if reasoning_model {
            if let Some(max_tok) = req.max_tokens {
                body["max_completion_tokens"] = json!(max_tok);
            }
            match requested_thinking {
                ThinkingLevel::Low => body["reasoning_effort"] = json!("low"),
                ThinkingLevel::Medium => body["reasoning_effort"] = json!("medium"),
                ThinkingLevel::High => body["reasoning_effort"] = json!("high"),
                ThinkingLevel::Max => {
                    body["reasoning_effort"] = json!("high");
                    effective_thinking = ThinkingLevel::High;
                    thinking_note = Some("clamped thinking max -> high for openai".to_string());
                }
                ThinkingLevel::Off => {
                    effective_thinking = ThinkingLevel::Auto;
                    thinking_note = Some(
                        "OpenAI reasoning model cannot disable reasoning; using model default (auto)"
                            .to_string(),
                    );
                }
                ThinkingLevel::Auto => {}
            }
        } else {
            if let Some(max_tok) = req.max_tokens {
                body["max_tokens"] = json!(max_tok);
            }
            if let Some(temp) = req.temperature {
                if temp.is_finite() {
                    body["temperature"] = json!(temp);
                }
            }
            if matches!(
                requested_thinking,
                ThinkingLevel::Low
                    | ThinkingLevel::Medium
                    | ThinkingLevel::High
                    | ThinkingLevel::Max
            ) {
                effective_thinking = ThinkingLevel::Off;
                thinking_note = Some(format!(
                    "model '{model}' does not support reasoning_effort; omitted (effective: off)"
                ));
            }
        }
        let http_req = agent
            .post(&url)
            .set("authorization", &format!("Bearer {key}"))
            .set("content-type", "application/json");
        let parsed =
            send_json_controlled("openai", http_req, body, Some(key), self.http_limits(req))?;
        let text = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "openai",
                message: "missing choices[0].message.content".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::OpenAi,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(effective_thinking),
            thinking_note,
        })
    }

    fn complete_openrouter(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("openrouter", req.model.as_deref())?;
        let key = key_opt.ok_or(AiError::MissingApiKey("OPENROUTER_API_KEY", "openrouter"))?;
        self.verify_api_url("openrouter", &base)?;
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model = cred_model;
        }
        let agent = self.agent_for_request(&base, req.timeout_secs);
        self.complete_openrouter_with_target(&agent, &eff_req, &base, &key)
    }

    pub(crate) fn complete_openrouter_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: &str,
    ) -> Result<ChatResponse, AiError> {
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/api/v1") || trimmed.ends_with("/v1") {
            format!("{trimmed}/chat/completions")
        } else {
            format!("{trimmed}/api/v1/chat/completions")
        };
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "anthropic/claude-3.5-sonnet".to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling openrouter ({model})"),
            },
        );
        let mut body = json!({
            "model": model,
            "messages": build_openai_messages(req),
        });
        if let Some(max_tok) = req.max_tokens {
            body["max_tokens"] = json!(max_tok);
        }
        if let Some(temp) = req.temperature {
            if temp.is_finite() {
                body["temperature"] = json!(temp);
            }
        }
        let http_req = agent
            .post(&url)
            .set("authorization", &format!("Bearer {key}"))
            .set("http-referer", "https://github.com/akillness/jeo-bot")
            .set("x-title", "JeoBts")
            .set("content-type", "application/json");
        let parsed = send_json_controlled(
            "openrouter",
            http_req,
            body,
            Some(key),
            self.http_limits(req),
        )?;
        let text = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "openrouter",
                message: "missing choices[0].message.content".to_string(),
            })?
            .to_string();
        let thinking_note = match req.thinking {
            Some(
                ThinkingLevel::Off
                | ThinkingLevel::Low
                | ThinkingLevel::Medium
                | ThinkingLevel::High
                | ThinkingLevel::Max,
            ) => Some(
                "openrouter provider does not map thinking_level directly; omitted from request"
                    .to_string(),
            ),
            Some(ThinkingLevel::Auto) | None => None,
        };
        Ok(ChatResponse {
            provider: ProviderKind::OpenRouter,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: req.thinking.or(Some(ThinkingLevel::Auto)),
            thinking_note,
        })
    }

    fn complete_gemini(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("gemini", req.model.as_deref())?;
        let key = key_opt.ok_or(AiError::MissingApiKey("GEMINI_API_KEY", "gemini"))?;
        self.verify_api_url("gemini", &base)?;
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model = cred_model;
        }
        let agent = self.agent_for_request(&base, req.timeout_secs);
        self.complete_gemini_with_target(&agent, &eff_req, &base, &key)
    }

    pub(crate) fn complete_gemini_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: &str,
    ) -> Result<ChatResponse, AiError> {
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "gemini-2.5-flash".to_string());
        if model.is_empty()
            || !model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(AiError::BadResponse {
                provider: "gemini",
                message: "invalid gemini model identifier".to_string(),
            });
        }
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling gemini ({model})"),
            },
        );
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/v1beta") {
            format!("{trimmed}/models/{model}:generateContent")
        } else {
            format!("{trimmed}/v1beta/models/{model}:generateContent")
        };
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let thinking_budget: Option<u32> = match requested_thinking {
            ThinkingLevel::Off => Some(0),
            ThinkingLevel::Low => Some(1024),
            ThinkingLevel::Medium => Some(4096),
            ThinkingLevel::High => Some(8192),
            ThinkingLevel::Max => Some(24576),
            ThinkingLevel::Auto => None,
        };
        let contents = build_gemini_contents(req);
        let mut body = json!({
            "contents": contents,
        });
        if !req.system_prompt.trim().is_empty() {
            body["system_instruction"] = json!({ "parts": [{ "text": req.system_prompt }] });
        }
        if req.max_tokens.is_some() || req.temperature.is_some() || thinking_budget.is_some() {
            let mut gen_cfg = serde_json::Map::new();
            if let Some(mt) = req.max_tokens {
                gen_cfg.insert("maxOutputTokens".to_string(), json!(mt));
            }
            if let Some(temp) = req.temperature {
                if temp.is_finite() {
                    gen_cfg.insert("temperature".to_string(), json!(temp));
                }
            }
            if let Some(budget) = thinking_budget {
                gen_cfg.insert(
                    "thinkingConfig".to_string(),
                    json!({ "thinkingBudget": budget }),
                );
            }
            if !gen_cfg.is_empty() {
                body["generationConfig"] = serde_json::Value::Object(gen_cfg);
            }
        }
        let http_req = agent
            .post(&url)
            .set("x-goog-api-key", key)
            .set("content-type", "application/json");
        let parsed =
            send_json_controlled("gemini", http_req, body, Some(key), self.http_limits(req))?;
        let text_parts: Vec<&str> = parsed["candidates"][0]["content"]["parts"]
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter(|p| p["thought"].as_bool() != Some(true))
                    .filter_map(|p| p["text"].as_str())
                    .collect()
            })
            .unwrap_or_default();
        if text_parts.is_empty() {
            return Err(AiError::BadResponse {
                provider: "gemini",
                message: "missing non-thought text part in candidates[0].content.parts".to_string(),
            });
        }
        let text = text_parts.join("\n");
        Ok(ChatResponse {
            provider: ProviderKind::Gemini,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(requested_thinking),
            thinking_note: None,
        })
    }

    fn complete_ollama(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (_, host, cred_model) =
            self.resolve_direct_api_provider("ollama", req.model.as_deref())?;
        self.verify_api_url("ollama", &host)?;
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model =
                cred_model.or_else(|| Some(api_provider_default_model("ollama").to_string()));
        }
        let agent = self.agent_for_request(&host, req.timeout_secs);
        self.complete_ollama_with_target(&agent, &eff_req, &host)
    }

    pub(crate) fn complete_ollama_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        host: &str,
    ) -> Result<ChatResponse, AiError> {
        let trimmed = host.trim_end_matches('/');
        let url = if trimmed.ends_with("/chat/completions") {
            trimmed.to_string()
        } else if trimmed.ends_with("/v1") {
            format!("{trimmed}/chat/completions")
        } else {
            format!("{trimmed}/v1/chat/completions")
        };
        let model = req.model.clone().unwrap_or_else(|| "llama3.2".to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling ollama ({model})"),
            },
        );
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let mut body = json!({
            "model": model,
            "messages": build_openai_messages(req),
        });
        if let Some(max_tok) = req.max_tokens {
            body["max_tokens"] = json!(max_tok);
        }
        if let Some(temp) = req.temperature {
            if temp.is_finite() {
                body["temperature"] = json!(temp);
            }
        }
        let (effective_thinking, thinking_note) = if requested_thinking == ThinkingLevel::Auto {
            (ThinkingLevel::Auto, None)
        } else {
            (
                ThinkingLevel::Auto,
                Some(format!(
                    "Ollama /v1/chat/completions does not support native thinking toggle (requested '{}'; effective: auto)",
                    requested_thinking.as_str()
                )),
            )
        };
        let http_req = agent.post(&url).set("content-type", "application/json");
        let parsed = send_json_controlled("ollama", http_req, body, None, self.http_limits(req))?;
        let text = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "ollama",
                message: "missing choices[0].message.content".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::Ollama,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(effective_thinking),
            thinking_note,
        })
    }

    fn complete_llama_cpp(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("llama-cpp", req.model.as_deref())?;
        self.verify_api_url("llama-cpp", &base)?;
        let eff_key = key_opt;
        let safe_agent = self.agent_for_request(&base, req.timeout_secs);
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model =
                cred_model.or_else(|| Some(api_provider_default_model("llama-cpp").to_string()));
        }
        self.complete_llama_cpp_with_target(&safe_agent, &eff_req, &base, eff_key.as_deref())
    }

    pub(crate) fn complete_llama_cpp_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: Option<&str>,
    ) -> Result<ChatResponse, AiError> {
        self.complete_openai_compat_server_with_target(
            ProviderKind::LlamaCpp,
            "llama-cpp",
            api_provider_default_model("llama-cpp"),
            agent,
            req,
            base,
            key,
        )
    }

    fn complete_vllm(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let (key_opt, base, cred_model) =
            self.resolve_direct_api_provider("vllm", req.model.as_deref())?;
        self.verify_api_url("vllm", &base)?;
        let eff_key = key_opt;
        let safe_agent = self.agent_for_request(&base, req.timeout_secs);
        let mut eff_req = req.clone();
        if eff_req.model.is_none() {
            eff_req.model =
                cred_model.or_else(|| Some(api_provider_default_model("vllm").to_string()));
        }
        self.complete_vllm_with_target(&safe_agent, &eff_req, &base, eff_key.as_deref())
    }

    pub(crate) fn complete_vllm_with_target(
        &self,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: Option<&str>,
    ) -> Result<ChatResponse, AiError> {
        self.complete_openai_compat_server_with_target(
            ProviderKind::Vllm,
            "vllm",
            api_provider_default_model("vllm"),
            agent,
            req,
            base,
            key,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn complete_openai_compat_server_with_target(
        &self,
        provider_kind: ProviderKind,
        provider_label: &'static str,
        default_model: &'static str,
        agent: &ureq::Agent,
        req: &ChatRequest,
        base: &str,
        key: Option<&str>,
    ) -> Result<ChatResponse, AiError> {
        let norm_base = normalize_openai_compat_base_url(base);
        let trimmed = norm_base.trim_end_matches('/');
        let url = if trimmed.ends_with("/chat/completions") {
            trimmed.to_string()
        } else if trimmed.ends_with("/v1") || trimmed.ends_with("/api/v1") {
            format!("{trimmed}/chat/completions")
        } else {
            format!("{trimmed}/v1/chat/completions")
        };
        let model = req
            .model
            .clone()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| default_model.to_string());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!("calling {provider_label} ({model})"),
            },
        );
        let mut body = json!({
            "model": model,
            "messages": build_openai_messages(req),
        });
        if let Some(max_tok) = req.max_tokens {
            body["max_tokens"] = json!(max_tok);
        }
        if let Some(temp) = req.temperature {
            if temp.is_finite() {
                body["temperature"] = json!(temp);
            }
        }
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let (effective_thinking, thinking_note) = if requested_thinking == ThinkingLevel::Auto {
            (ThinkingLevel::Auto, None)
        } else {
            (
                ThinkingLevel::Auto,
                Some(format!(
                    "{provider_label} /v1/chat/completions uses server/model default thinking (requested '{}'; effective: auto)",
                    requested_thinking.as_str()
                )),
            )
        };
        let clean_key = key.map(str::trim).filter(|s| !s.is_empty());
        let mut http_req = agent.post(&url).set("content-type", "application/json");
        if let Some(k) = clean_key {
            http_req = http_req.set("authorization", &format!("Bearer {k}"));
        }
        let parsed = send_json_controlled(
            provider_label,
            http_req,
            body,
            clean_key,
            self.http_limits(req),
        )?;
        let msg = &parsed["choices"][0]["message"];
        let text = msg["content"]
            .as_str()
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                msg["reasoning_content"]
                    .as_str()
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                msg["reasoning"]
                    .as_str()
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty())
            })
            .ok_or_else(|| AiError::BadResponse {
                provider: provider_label,
                message: "missing choices[0].message.content".to_string(),
            })?;
        Ok(ChatResponse {
            provider: provider_kind,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(effective_thinking),
            thinking_note,
        })
    }
}

fn build_openai_messages(req: &ChatRequest) -> Vec<serde_json::Value> {
    let mut msgs = Vec::new();
    if !req.system_prompt.trim().is_empty() {
        msgs.push(json!({ "role": "system", "content": req.system_prompt }));
    }
    if let Some(ref history) = req.messages {
        for m in history {
            msgs.push(json!({ "role": m.role, "content": m.content }));
        }
    } else {
        msgs.push(json!({ "role": "user", "content": req.user_prompt }));
    }
    msgs
}

fn build_anthropic_messages(req: &ChatRequest) -> Vec<serde_json::Value> {
    if let Some(ref history) = req.messages {
        let mut out: Vec<serde_json::Value> = history
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| {
                let role = if m.role == "assistant" {
                    "assistant"
                } else {
                    "user"
                };
                json!({ "role": role, "content": m.content })
            })
            .collect();
        if !out.is_empty() {
            return out;
        }
        out.push(json!({ "role": "user", "content": req.user_prompt }));
        out
    } else {
        vec![json!({ "role": "user", "content": req.user_prompt })]
    }
}

fn build_gemini_contents(req: &ChatRequest) -> Vec<serde_json::Value> {
    if let Some(ref history) = req.messages {
        let mut out: Vec<serde_json::Value> = history
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| {
                let role = if m.role == "assistant" {
                    "model"
                } else {
                    "user"
                };
                json!({ "role": role, "parts": [{ "text": m.content }] })
            })
            .collect();
        if !out.is_empty() {
            return out;
        }
        out.push(json!({ "role": "user", "parts": [{ "text": req.user_prompt }] }));
        out
    } else {
        vec![json!({ "role": "user", "parts": [{ "text": req.user_prompt }] })]
    }
}

fn escape_tag_prefix_ci(input: &str, needle_lower: &[u8]) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut last = 0;
    while i + needle_lower.len() <= bytes.len() {
        if bytes[i..i + needle_lower.len()].eq_ignore_ascii_case(needle_lower) {
            out.push_str(&input[last..i]);
            out.push_str("&lt;");
            out.push_str(&input[i + 1..i + needle_lower.len()]);
            i += needle_lower.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&input[last..]);
    out
}

fn escape_closing_fence_tags(text: &str) -> String {
    let step1 = escape_tag_prefix_ci(text, b"</turn");
    escape_tag_prefix_ci(&step1, b"</conversation-history")
}

pub(crate) fn build_claude_cli_stdin_prompt(req: &ChatRequest) -> String {
    let Some(ref history) = req.messages else {
        return req.user_prompt.clone();
    };
    let turns: Vec<&ChatMessage> = history
        .iter()
        .filter(|m| !matches!(m.role.to_ascii_lowercase().as_str(), "system" | "developer"))
        .collect();
    if turns.is_empty() {
        return req.user_prompt.clone();
    }
    if turns.len() == 1 && turns[0].role.eq_ignore_ascii_case("user") {
        return turns[0].content.clone();
    }
    let (prior, latest_user) = if turns
        .last()
        .is_some_and(|m| m.role.eq_ignore_ascii_case("user"))
    {
        (
            &turns[..turns.len() - 1],
            Some(turns[turns.len() - 1].content.as_str()),
        )
    } else {
        (&turns[..], None)
    };
    let mut out = String::from("<conversation-history>\n");
    for msg in prior {
        let role = if msg.role.eq_ignore_ascii_case("assistant") {
            "assistant"
        } else {
            "user"
        };
        out.push_str("<turn role=\"");
        out.push_str(role);
        out.push_str("\">\n");
        out.push_str(&escape_closing_fence_tags(&msg.content));
        out.push_str("\n</turn>\n");
    }
    out.push_str("</conversation-history>");
    if let Some(latest) = latest_user {
        if !latest.is_empty() {
            out.push_str("\n\n");
            out.push_str(latest);
        }
    }
    out
}

pub(crate) fn is_context_overflow_raw(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    [
        "context",
        "too long",
        "too many tokens",
        "maximum token",
        "max_tokens",
        "token limit",
        "input length",
        "length_exceeded",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn is_retryable_cli_error_raw(raw: &str) -> bool {
    let lower = raw
        .replace(['\u{2019}', '\u{2018}'], "'")
        .to_ascii_lowercase();
    [
        "rate limit",
        "rate_limit",
        "overloaded",
        "429",
        "529",
        "503",
        "timeout",
        "timed out",
        "auth",
        "unauthorized",
        "login",
        "token expired",
        "invalid_grant",
        "re-authenticate",
        "sign in",
        "401",
        "403",
        "502",
        "504",
        "bad gateway",
        "gateway timeout",
        "you've hit your limit",
        "hit your limit",
        "hit your session limit",
        "session limit",
        "usage limit",
        "usage limit reached",
        "monthly spend limit",
        "spend limit",
        "out of usage credits",
        "limit reached",
        "5-hour limit",
        "credit balance",
        "quota exceeded",
        "insufficient_quota",
        "api error: 500",
        "api error: 502",
        "api error: 503",
        "api error: 504",
        "api error: 529",
        "internal server error",
        "connection error",
        "econnrefused",
        "econnreset",
        "etimedout",
        "fetch failed",
        "unexpected argument",
        "unknown option",
        "unrecognized option",
        "invalid option",
        "took \"",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn is_cli_auth_error_raw(raw: &str) -> bool {
    let lower = raw
        .replace(['\u{2019}', '\u{2018}'], "'")
        .to_ascii_lowercase();
    [
        "token expired",
        "invalid_grant",
        "re-authenticate",
        "unauthorized",
        "not signed in",
        "not logged in",
        "signed out",
        "please sign in",
        "sign in again",
        "auth expired",
        "session expired",
        "authentication failed",
        "unauthenticated",
        "401",
        "403",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn is_timeout_error_message(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("deadline")
        || lower.contains("os error 10060")
        || lower.contains("did not properly respond after a period of time")
}

pub(crate) fn is_io_timeout(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::TimedOut
        || err.raw_os_error() == Some(10060)
        || is_timeout_error_message(&err.to_string())
}

fn error_chain_has_timeout(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(io_err) = e.downcast_ref::<std::io::Error>() {
            if is_io_timeout(io_err) {
                return true;
            }
        }
        cur = e.source();
    }
    false
}

fn classify_transport_err(
    provider: &'static str,
    err: &(dyn std::error::Error + 'static),
    raw: String,
    key: Option<&str>,
    timeout_secs: Option<u64>,
) -> AiError {
    let is_timeout = is_timeout_error_message(&raw) || error_chain_has_timeout(err);
    let scrubbed = match key {
        Some(k) => scrub_key(&raw, k),
        None => raw,
    };
    if is_timeout {
        AiError::Timeout {
            provider,
            timeout_secs: timeout_secs.unwrap_or(DEFAULT_HTTP_TIMEOUT_SECS),
        }
    } else {
        AiError::Http {
            provider,
            message: redact_secrets(&scrubbed).text,
        }
    }
}

fn map_ureq_err(
    provider: &'static str,
    err: ureq::Error,
    key: Option<&str>,
    timeout_secs: Option<u64>,
) -> AiError {
    match err {
        ureq::Error::Status(status, resp) => {
            let mut buf = Vec::new();
            let _ = resp.into_reader().take(4096).read_to_end(&mut buf);
            let raw_body = String::from_utf8_lossy(&buf);
            let context_overflow = status == 413
                || (matches!(status, 400 | 422) && is_context_overflow_raw(&raw_body));
            let scrubbed = match key {
                Some(k) => scrub_key(&raw_body, k),
                None => raw_body.into_owned(),
            };
            let msg = redact_secrets(&scrubbed)
                .text
                .chars()
                .take(400)
                .collect::<String>();
            AiError::HttpStatus {
                provider,
                status,
                message: msg,
                context_overflow,
            }
        }
        ureq::Error::Transport(tr) => {
            classify_transport_err(provider, &tr, tr.to_string(), key, timeout_secs)
        }
    }
}

pub fn probe_claude_cli(claude_config_dir: Option<&str>) -> ClaudeCliStatus {
    let bin = crate::cli_agents::resolve_cli_agent_binary(CliAgentKind::Claude, None);
    probe_claude_cli_with_bin(&bin, claude_config_dir)
}

pub fn probe_claude_cli_with_bin(bin: &str, claude_config_dir: Option<&str>) -> ClaudeCliStatus {
    probe_claude_cli_with_bin_mode(bin, claude_config_dir, true)
}

pub(crate) fn probe_claude_cli_with_bin_mode(
    bin: &str,
    claude_config_dir: Option<&str>,
    check_effort: bool,
) -> ClaudeCliStatus {
    let unavailable = ClaudeCliStatus {
        available: false,
        version: None,
        logged_in: false,
        auth_method: None,
        supports_effort: false,
    };
    let Ok(clean_env) = build_claude_cli_env(claude_config_dir) else {
        return unavailable;
    };
    let version_args = vec!["--version".to_string()];
    let Ok(ver_out) = run_cli_bounded(
        "claude-cli",
        bin,
        &version_args,
        &clean_env,
        None,
        None,
        PROBE_CLI_TIMEOUT_SECS,
    ) else {
        return unavailable;
    };
    if !ver_out.status.success() {
        return unavailable;
    }
    let version = String::from_utf8_lossy(&ver_out.stdout)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| {
            let scrubbed = redact_secrets(line).text;
            scrubbed.chars().take(120).collect::<String>()
        });

    let auth_args = vec!["auth".to_string(), "status".to_string()];
    let (logged_in, auth_method) = match run_cli_bounded(
        "claude-cli",
        bin,
        &auth_args,
        &clean_env,
        None,
        None,
        PROBE_CLI_TIMEOUT_SECS,
    ) {
        Ok(auth_out) if !auth_out.stdout_truncated => {
            let raw = String::from_utf8_lossy(&auth_out.stdout);
            if let Some(val) = parse_first_json_object(raw.trim()) {
                let is_logged = val["loggedIn"].as_bool().unwrap_or(false);
                let method = val["authMethod"]
                    .as_str()
                    .map(|s| redact_secrets(s).text)
                    .filter(|s| !s.is_empty());
                (is_logged, method)
            } else {
                (false, None)
            }
        }
        _ => (false, None),
    };

    let supports_effort = if check_effort {
        let help_args = vec!["--help".to_string()];
        run_cli_bounded(
            "claude-cli",
            bin,
            &help_args,
            &clean_env,
            None,
            None,
            PROBE_CLI_TIMEOUT_SECS,
        )
        .is_ok_and(|out| {
            out.status.success()
                && (String::from_utf8_lossy(&out.stdout).contains("--effort")
                    || String::from_utf8_lossy(&out.stderr).contains("--effort"))
        })
    } else {
        false
    };

    ClaudeCliStatus {
        available: true,
        version,
        logged_in,
        auth_method,
        supports_effort,
    }
}

pub(crate) struct CliOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) stdout_truncated: bool,
    pub(crate) stderr_truncated: bool,
}

#[cfg(unix)]
fn resolve_kill_bin() -> &'static str {
    for candidate in ["/bin/kill", "/usr/bin/kill"] {
        if Path::new(candidate).is_file() {
            return candidate;
        }
    }
    "kill"
}

#[cfg(unix)]
fn is_esrch_stderr(stderr: &[u8]) -> bool {
    let msg = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    msg.contains("no such process") || msg.contains("esrch")
}

#[cfg(unix)]
fn signal_process_group(pgid: u32, signal: &str) -> bool {
    if pgid == 0 {
        return false;
    }
    let kill_bin = resolve_kill_bin();
    let neg_pgid = format!("-{pgid}");
    let dash_sig = format!("-{signal}");
    let attempts: [&[&str]; 3] = [
        // GNU procps-ng 4.x requires `--` before a negative PGID; BSD kill accepts it too.
        &["-s", signal, "--", &neg_pgid],
        &["-s", signal, &neg_pgid],
        &[&dash_sig, &neg_pgid],
    ];
    for args in attempts {
        if let Ok(output) = Command::new(kill_bin)
            .env("LC_ALL", "C")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
        {
            if output.status.success() || is_esrch_stderr(&output.stderr) {
                return true;
            }
        }
    }
    Command::new("/bin/sh")
        .env("LC_ALL", "C")
        .args([
            "-c",
            "kill -s \"$1\" -- -\"$2\" 2>/dev/null || kill -s \"$1\" -\"$2\" 2>/dev/null || kill -\"$1\" -\"$2\" 2>/dev/null",
            "_",
            signal,
            &pgid.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    static SPAWN_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    SPAWN_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(unix)]
fn spawn_pgid_watchdog(child_pgid: u32) -> Option<(Child, Option<std::process::ChildStdin>)> {
    use std::os::unix::process::CommandExt;
    if child_pgid == 0 {
        return None;
    }
    let mut cmd = Command::new("/bin/sh");
    // Own process group so terminal SIGINT on JeoBts's foreground group does not kill
    // the watchdog before it sees pipe EOF and terminates -<child_pgid>.
    cmd.process_group(0)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .args([
            "-c",
            "IFS= read -r line; [ \"$line\" = \"ok\" ] && exit 0; (/bin/kill -s TERM -- -\"$1\" 2>/dev/null || /usr/bin/kill -s TERM -- -\"$1\" 2>/dev/null || kill -s TERM -- -\"$1\" 2>/dev/null || kill -s TERM -\"$1\" 2>/dev/null || kill -TERM -\"$1\" 2>/dev/null || true); (sleep 0.2 2>/dev/null || sleep 1); (/bin/kill -s KILL -- -\"$1\" 2>/dev/null || /usr/bin/kill -s KILL -- -\"$1\" 2>/dev/null || kill -s KILL -- -\"$1\" 2>/dev/null || kill -s KILL -\"$1\" 2>/dev/null || kill -KILL -\"$1\" 2>/dev/null || true)",
            "_",
            &child_pgid.to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut wd = {
        let _spawn_guard = spawn_lock();
        cmd.spawn().ok()?
    };
    let wd_stdin = wd.stdin.take();
    Some((wd, wd_stdin))
}

struct ChildGuard {
    child: Option<Child>,
    #[cfg(unix)]
    watchdog: Option<(Child, Option<std::process::ChildStdin>)>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        #[cfg(unix)]
        let watchdog = spawn_pgid_watchdog(child.id());
        Self {
            child: Some(child),
            #[cfg(unix)]
            watchdog,
        }
    }

    fn as_mut(&mut self) -> Option<&mut Child> {
        self.child.as_mut()
    }

    fn disarm_watchdog(&mut self) {
        #[cfg(unix)]
        if let Some((mut wd, wd_stdin)) = self.watchdog.take() {
            if let Some(mut stdin) = wd_stdin {
                let _ = stdin.write_all(b"ok\n");
                let _ = stdin.flush();
                drop(stdin);
            }
            for _ in 0..50 {
                if let Ok(Some(_)) = wd.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let _ = wd.kill();
            let _ = wd.wait();
        }
    }

    fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.child.take() {
            #[cfg(unix)]
            {
                let pid = child.id();
                if pid > 0 {
                    // Safe zero-`unsafe` process-group termination via POSIX `kill -s <SIG> -- -<pgid>`
                    // (child is spawned with `CommandExt::process_group(0)`).
                    // Keep the direct child unreaped during the grace period so its
                    // PID/PGID cannot be reused, and ALWAYS send group SIGKILL so
                    // `trap '' TERM` grandchildren cannot survive a timeout (L-b).
                    // Shell commands of the agent may run in a group of their own.
                    let tree = process_tree::ProcessTree::of(pid);
                    let _ = signal_process_group(pid, "TERM");
                    thread::sleep(Duration::from_millis(150));
                    let left = tree.still_running();
                    let _ = signal_process_group(pid, "KILL");
                    process_tree::kill_all(resolve_kill_bin(), &left);
                }
            }
            #[cfg(windows)]
            {
                let pid = child.id();
                process_tree::kill_tree_windows(pid);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        self.disarm_watchdog();
    }

    fn mark_reaped(&mut self) {
        self.child = None;
        self.disarm_watchdog();
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

pub(crate) fn build_claude_cli_env(
    claude_config_dir: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    let base: BTreeMap<String, String> = std::env::vars().collect();
    build_claude_cli_env_from_base(&base, claude_config_dir)
}

const CLAUDE_CLI_STRIPPED_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
    "PERPLEXITY_API_KEY",
    "KIMI_API_KEY",
    "MOONSHOT_API_KEY",
    "OLLAMA_HOST",
    "CODEX_HOME",
    "GEMINI_CLI_HOME",
    "PI_CODING_AGENT_DIR",
    "JEO_GEMINI_CREDS_PATH",
    "JEO_BOT_HOME",
    "JEO_BOTS_HOME",
    "JEO_BOT_TURN_SLUG",
    "JEO_SESSION_DIR",
    "JEO_WIKI_ROOT",
    "JEO_NO_MEMORY",
    "JEO_STATIC_MEMORY",
    "JEO_CONFIG_DIR",
];

fn build_claude_cli_env_from_base(
    base: &BTreeMap<String, String>,
    claude_config_dir: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    let mut extra = BTreeMap::new();
    if let Some(dir) = claude_config_dir {
        if dir.contains('\0') {
            return Err("claude_config_dir contains NUL byte".to_string());
        }
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            extra.insert("CLAUDE_CONFIG_DIR".to_string(), None);
        } else {
            extra.insert("CLAUDE_CONFIG_DIR".to_string(), Some(trimmed.to_string()));
        }
    } else if let Some(inherited) = base.get("CLAUDE_CONFIG_DIR") {
        if inherited.contains('\0') {
            return Err("inherited CLAUDE_CONFIG_DIR contains NUL byte".to_string());
        }
        if inherited.trim().is_empty() {
            extra.insert("CLAUDE_CONFIG_DIR".to_string(), None);
        }
    }
    let mut filtered = build_bot_child_env(base, &extra);
    // Strip unrelated provider API keys & credential paths so claude-cli relies on its own login/config dir.
    filtered.retain(|k, _| {
        !CLAUDE_CLI_STRIPPED_KEYS.contains(&k.as_str()) && !k.starts_with("JEO_PROVIDER_")
    });
    Ok(filtered)
}

struct StreamBuffer {
    buf: Vec<u8>,
    truncated: bool,
    done: bool,
}

type SharedStream = Arc<(Mutex<StreamBuffer>, Condvar)>;

struct StreamDoneGuard<'a>(&'a SharedStream);

impl Drop for StreamDoneGuard<'_> {
    fn drop(&mut self) {
        let (lock, cvar) = &**self.0;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.done = true;
        cvar.notify_all();
    }
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    pipe: Option<R>,
    max_bytes: usize,
) -> SharedStream {
    let state = Arc::new((
        Mutex::new(StreamBuffer {
            buf: Vec::new(),
            truncated: false,
            done: pipe.is_none(),
        }),
        Condvar::new(),
    ));
    let Some(mut reader) = pipe else {
        return state;
    };
    let worker_state = Arc::clone(&state);
    // Intentionally detached (no JoinHandle::join): if a setsid()-escaped grandchild keeps
    // stdout/stderr open after SIGKILL, run_cli_bounded must still return accumulated bytes
    // cleanly without hanging. StreamDoneGuard wakes waiters on normal exit or unwind.
    thread::spawn(move || {
        let _done_guard = StreamDoneGuard(&worker_state);
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let (lock, _) = &*worker_state;
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if st.buf.len() < max_bytes {
                        let rem = max_bytes - st.buf.len();
                        let take = n.min(rem);
                        st.buf.extend_from_slice(&chunk[..take]);
                        if n > rem {
                            st.truncated = true;
                        }
                    } else {
                        st.truncated = true;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    state
}

fn wait_for_streams_eof(stdout: &SharedStream, stderr: &SharedStream, deadline: Instant) -> bool {
    let wait_one = |stream: &SharedStream| {
        let (lock, cvar) = &**stream;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !st.done {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, _) = cvar
                .wait_timeout(st, deadline.saturating_duration_since(now))
                .unwrap_or_else(|e| e.into_inner());
            st = next;
        }
        true
    };
    let out_done = wait_one(stdout);
    let err_done = wait_one(stderr);
    out_done && err_done
}

fn take_stream_output(stream: &SharedStream) -> (Vec<u8>, bool) {
    let (lock, _) = &**stream;
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    (std::mem::take(&mut st.buf), st.truncated)
}

/// [`run_cli_controlled`] for short probes that nobody cancels.
pub(crate) fn run_cli_bounded(
    provider: &'static str,
    bin: &str,
    args: &[String],
    clean_env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    stdin_bytes: Option<&[u8]>,
    timeout_secs: u64,
) -> Result<CliOutput, AiError> {
    run_cli_controlled(
        provider,
        bin,
        args,
        clean_env,
        cwd,
        stdin_bytes,
        RunLimits::new(timeout_secs, &RunControl::default()),
    )
}

/// Run a CLI until it exits, its limits are reached, or the run is cancelled. Whatever the
/// reason, the child and its process group are gone when this returns.
pub(crate) fn run_cli_controlled(
    provider: &'static str,
    bin: &str,
    args: &[String],
    clean_env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    stdin_bytes: Option<&[u8]>,
    limits: RunLimits<'_>,
) -> Result<CliOutput, AiError> {
    limits.control.check(provider)?;
    let mut cmd = Command::new(bin);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let effective_env = crate::cli_agents::env_with_bin_dir_in_path(bin, clean_env);
    cmd.args(args)
        .env_clear()
        .envs(&effective_env)
        .stdin(if stdin_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let spawned = {
        let _spawn_guard = spawn_lock();
        cmd.spawn()
    }
    .map_err(|e| {
        let message = format!("failed to spawn '{bin}': {e}");
        if e.kind() == std::io::ErrorKind::NotFound {
            AiError::NotInstalled { provider, message }
        } else {
            AiError::Cli {
                provider,
                message,
                retryable: false,
            }
        }
    })?;
    let child_pgid = spawned.id();
    // Dropped after `guard`, so the count falls when the process is gone.
    let _counted = limits.control.cancel.agent_started();
    let mut guard = ChildGuard::new(spawned);

    if let Some(bytes) = stdin_bytes {
        if let Some(mut stdin) = guard.as_mut().and_then(|c| c.stdin.take()) {
            let data = bytes.to_vec();
            thread::spawn(move || {
                let _ = stdin.write_all(&data);
                let _ = stdin.flush();
                drop(stdin);
            });
        }
    }

    let stdout_state = spawn_bounded_reader(
        guard.as_mut().and_then(|c| c.stdout.take()),
        MAX_CLI_OUTPUT_BYTES,
    );
    let stderr_state = spawn_bounded_reader(
        guard.as_mut().and_then(|c| c.stderr.take()),
        MAX_CLI_OUTPUT_BYTES,
    );

    let deadline = Instant::now() + limits.timeout;
    let status = loop {
        let child = guard.as_mut().ok_or_else(|| AiError::Cli {
            provider,
            message: "child handle unexpectedly missing".to_string(),
            retryable: false,
        })?;
        match child.try_wait() {
            Ok(Some(st)) => {
                // Clear direct child handle while keeping the PGID watchdog armed until
                // any leaked grandchildren holding stdout/stderr pipes are cleaned up.
                guard.child = None;
                break st;
            }
            Ok(None) => {
                if limits.control.cancel.is_cancelled() {
                    guard.kill_and_wait();
                    return Err(AiError::Cancelled { provider });
                }
                if Instant::now() >= deadline {
                    // Terminate the entire process group (SIGTERM -> brief wait -> SIGKILL)
                    // via `/bin/kill` under `#![forbid(unsafe_code)]`, then reap the direct child.
                    guard.kill_and_wait();
                    return Err(AiError::Timeout {
                        provider,
                        timeout_secs: limits.timeout_secs(),
                    });
                }
                thread::sleep(Duration::from_millis(CLI_POLL_INTERVAL_MS));
            }
            Err(e) => {
                guard.kill_and_wait();
                return Err(AiError::Cli {
                    provider,
                    message: format!("failed waiting on '{bin}': {e}"),
                    retryable: false,
                });
            }
        }
    };

    // Wait up to 250ms for clean pipe EOF after direct child exits. If a grandchild still
    // holds stdout/stderr open, terminate the child's private process group (TERM -> ~100ms
    // grace -> KILL) so we never hang or discard bytes already captured from the direct child.
    let eof_clean = wait_for_streams_eof(
        &stdout_state,
        &stderr_state,
        Instant::now() + Duration::from_millis(250),
    );
    if !eof_clean {
        #[cfg(unix)]
        if child_pgid > 0 {
            let _ = signal_process_group(child_pgid, "TERM");
            let term_clean = wait_for_streams_eof(
                &stdout_state,
                &stderr_state,
                Instant::now() + Duration::from_millis(100),
            );
            if !term_clean {
                let _ = signal_process_group(child_pgid, "KILL");
                let _ = wait_for_streams_eof(
                    &stdout_state,
                    &stderr_state,
                    Instant::now() + Duration::from_millis(150),
                );
            }
        }
        #[cfg(not(unix))]
        let _ = child_pgid;
    }
    guard.mark_reaped();

    let (stdout, stdout_truncated) = take_stream_output(&stdout_state);
    let (stderr, stderr_truncated) = take_stream_output(&stderr_state);

    Ok(CliOutput {
        status,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

fn parse_first_json_matching(
    s: &str,
    open: char,
    pred: fn(&serde_json::Value) -> bool,
) -> Option<serde_json::Value> {
    let trimmed = s.trim_start();
    if trimmed.starts_with(open) {
        if let Some(val) = serde_json::Deserializer::from_str(trimmed)
            .into_iter::<serde_json::Value>()
            .next()
            .and_then(Result::ok)
            .filter(pred)
        {
            return Some(val);
        }
    }
    const MAX_CANDIDATES: usize = 64;
    let mut line_starts = Vec::new();
    let mut inline = Vec::new();
    let mut at_line_start = true;
    for (idx, ch) in s.char_indices() {
        if ch == '\n' || ch == '\r' {
            at_line_start = true;
            continue;
        }
        if at_line_start {
            if ch.is_whitespace() {
                continue;
            }
            if ch == open && line_starts.len() < MAX_CANDIDATES {
                line_starts.push(idx);
            }
            at_line_start = false;
        } else if ch == open && inline.len() < MAX_CANDIDATES {
            inline.push(idx);
        }
    }
    let candidates = line_starts.into_iter().chain(inline).take(MAX_CANDIDATES);
    for pos in candidates {
        if let Some(val) = serde_json::Deserializer::from_str(&s[pos..])
            .into_iter::<serde_json::Value>()
            .next()
            .and_then(Result::ok)
            .filter(pred)
        {
            return Some(val);
        }
    }
    None
}

/// The first JSON object in a model's answer, whatever text or code fence is around it.
pub fn parse_first_json_object(s: &str) -> Option<serde_json::Value> {
    parse_first_json_matching(s, '{', serde_json::Value::is_object)
}

pub(crate) fn parse_first_json_array(s: &str) -> Option<serde_json::Value> {
    parse_first_json_matching(s, '[', serde_json::Value::is_array)
}

fn has_env(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.trim().is_empty())
}

fn scrub_key(message: &str, key: &str) -> String {
    if key.len() >= 4 {
        message.replace(key, "[REDACTED]")
    } else {
        message.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_provider_is_deterministic_and_scrubs_keys() {
        let router = AiRouter::new();
        let mut overrides = BTreeMap::new();
        overrides.insert("ops".into(), "custom reply".into());
        let resp = router
            .complete(&ChatRequest {
                bot_slug: "ops".into(),
                system_prompt: "sys".into(),
                user_prompt: "ping".into(),
                model: None,
                provider: Some(ProviderKind::Mock),
                dry_run: true,
                mock_replies: overrides,
                ..Default::default()
            })
            .unwrap();
        assert!(resp.dry_run);
        assert_eq!(resp.provider, ProviderKind::Mock);
        assert_eq!(resp.text, "custom reply");
        assert_eq!(
            scrub_key("bad sk-secret-1234", "sk-secret-1234"),
            "bad [REDACTED]"
        );
    }

    #[test]
    fn provider_kind_parses_claude_cli_and_preserves_openai_serde() {
        assert_eq!(
            ProviderKind::from_str("claude-cli").unwrap(),
            ProviderKind::ClaudeCli
        );
        assert_eq!(
            ProviderKind::from_str("claude-code").unwrap(),
            ProviderKind::ClaudeCli
        );
        assert_eq!(
            ProviderKind::from_str("claude_cli").unwrap(),
            ProviderKind::ClaudeCli
        );
        assert_eq!(
            ProviderKind::from_str("claude_code").unwrap(),
            ProviderKind::ClaudeCli
        );
        assert_eq!(ProviderKind::ClaudeCli.as_str(), "claude-cli");
        assert_eq!(
            serde_json::to_string(&ProviderKind::ClaudeCli).unwrap(),
            "\"claude-cli\""
        );
        assert_eq!(
            serde_json::from_str::<ProviderKind>("\"claude-cli\"").unwrap(),
            ProviderKind::ClaudeCli
        );
        assert_eq!(
            serde_json::to_string(&ProviderKind::OpenAi).unwrap(),
            "\"openai\""
        );
    }

    #[test]
    fn build_claude_cli_env_forwards_parent_config_dir_and_strips_secrets() {
        let mut base = BTreeMap::new();
        base.insert("PATH".into(), "/usr/bin".into());
        base.insert("HOME".into(), "/tmp/home".into());
        base.insert("CLAUDE_CONFIG_DIR".into(), "/tmp/parent-claude-cfg".into());
        base.insert("HARNESS_SESSION_ID".into(), "harness-secret".into());
        base.insert("HARNESS_TOKEN".into(), "harness-tok".into());
        base.insert("DISCORD_BOT_TOKEN".into(), "disc-tok".into());
        base.insert("GITHUB_TOKEN".into(), "ghp_secret".into());
        base.insert("AWS_SECRET_ACCESS_KEY".into(), "aws-secret".into());
        base.insert("CLAUDECODE".into(), "1".into());
        base.insert("DYLD_INSERT_LIBRARIES".into(), "/tmp/evil.dylib".into());
        base.insert("NODE_OPTIONS".into(), "--require=/tmp/evil.js".into());
        base.insert("ANTHROPIC_API_KEY".into(), "sk-ant-should-strip".into());
        base.insert("OPENAI_API_KEY".into(), "sk-openai-should-strip".into());
        base.insert("CODEX_HOME".into(), "/tmp/codex-home".into());
        base.insert("JEO_PROVIDER_FOO".into(), "bar".into());

        // Inherits non-empty parent CLAUDE_CONFIG_DIR while stripping ambient harness & unrelated keys
        let inherited = build_claude_cli_env_from_base(&base, None).unwrap();
        assert_eq!(
            inherited.get("CLAUDE_CONFIG_DIR").map(String::as_str),
            Some("/tmp/parent-claude-cfg")
        );
        for blocked in [
            "HARNESS_SESSION_ID",
            "HARNESS_TOKEN",
            "DISCORD_BOT_TOKEN",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "CLAUDECODE",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "CODEX_HOME",
            "JEO_PROVIDER_FOO",
        ] {
            assert!(
                !inherited.contains_key(blocked),
                "{blocked} must be stripped"
            );
        }

        // Also verify internal JEO_* and cross-agent config dirs are stripped
        let mut extra_base = base.clone();
        for key in [
            "GEMINI_CLI_HOME",
            "PI_CODING_AGENT_DIR",
            "JEO_BOT_HOME",
            "JEO_BOTS_HOME",
            "JEO_BOT_TURN_SLUG",
            "JEO_SESSION_DIR",
            "JEO_WIKI_ROOT",
            "JEO_NO_MEMORY",
            "JEO_STATIC_MEMORY",
            "JEO_CONFIG_DIR",
        ] {
            extra_base.insert(key.into(), "/tmp/leak".into());
        }
        let stripped = build_claude_cli_env_from_base(&extra_base, None).unwrap();
        for blocked in [
            "GEMINI_CLI_HOME",
            "PI_CODING_AGENT_DIR",
            "JEO_BOT_HOME",
            "JEO_BOTS_HOME",
            "JEO_BOT_TURN_SLUG",
            "JEO_SESSION_DIR",
            "JEO_WIKI_ROOT",
            "JEO_NO_MEMORY",
            "JEO_STATIC_MEMORY",
            "JEO_CONFIG_DIR",
        ] {
            assert!(
                !stripped.contains_key(blocked),
                "{blocked} must be stripped from claude-cli env"
            );
        }

        // Explicit blank claude_config_dir clears CLAUDE_CONFIG_DIR instead of inheriting parent
        let cleared = build_claude_cli_env_from_base(&base, Some("   ")).unwrap();
        assert!(!cleared.contains_key("CLAUDE_CONFIG_DIR"));

        // Explicit claude_config_dir overrides inherited value
        let overridden = build_claude_cli_env_from_base(&base, Some("/tmp/override-cfg")).unwrap();
        assert_eq!(
            overridden.get("CLAUDE_CONFIG_DIR").map(String::as_str),
            Some("/tmp/override-cfg")
        );

        // Blank inherited CLAUDE_CONFIG_DIR is omitted cleanly
        let mut blank_base = base.clone();
        blank_base.insert("CLAUDE_CONFIG_DIR".into(), "   ".into());
        let blank_env = build_claude_cli_env_from_base(&blank_base, None).unwrap();
        assert!(!blank_env.contains_key("CLAUDE_CONFIG_DIR"));

        // NUL byte rejected
        assert!(build_claude_cli_env_from_base(&base, Some("/tmp/bad\0dir")).is_err());
        let mut nul_base = base;
        nul_base.insert("CLAUDE_CONFIG_DIR".into(), "/tmp/bad\0inherited".into());
        assert!(build_claude_cli_env_from_base(&nul_base, None).is_err());
    }

    #[cfg(unix)]
    mod unix_stub_tests {
        use super::*;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        fn make_stub_script(name: &str, body: &str) -> std::path::PathBuf {
            let id = jeo_bot_store::random_hex(6).unwrap();
            let dir = std::env::temp_dir().join(format!("jeo-bot-ai-stub-{name}-{id}"));
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("claude-stub");
            let full = format!("#!/bin/sh\n{body}\n");
            fs::write(&path, full).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        fn cleanup(script: &Path) {
            if let Some(dir) = script.parent() {
                let _ = fs::remove_dir_all(dir);
            }
        }

        #[test]
        fn claude_cli_happy_path_env_isolation_and_stdin_prompt() {
            let script = make_stub_script(
                "happy",
                r#"set -eu
PROMPT=$(cat)
ARGS="$*"
OUT_CFG="${CLAUDE_CONFIG_DIR:-MISSING}"
OUT_HARNESS="${HARNESS_SESSION_ID:-ABSENT}"
OUT_DISC="${DISCORD_BOT_TOKEN:-ABSENT}"
OUT_GH="${GITHUB_TOKEN:-ABSENT}"
OUT_CC="${CLAUDECODE:-ABSENT}"
if [ -n "$OUT_CFG" ] && [ "$OUT_HARNESS" = "ABSENT" ] && [ "$OUT_DISC" = "ABSENT" ] && [ "$OUT_GH" = "ABSENT" ] && [ "$OUT_CC" = "ABSENT" ]; then
  case "$ARGS" in
    *"--safe-mode"*--tools\ *)
      printf '{"is_error":false,"result":"OK:%s|cfg=%s","modelUsage":{"claude-sonnet-test":{}}}\n' "$PROMPT" "$OUT_CFG"
      exit 0
      ;;
  esac
fi
printf 'bad env/args: harness=%s disc=%s gh=%s cc=%s args=%s\n' "$OUT_HARNESS" "$OUT_DISC" "$OUT_GH" "$OUT_CC" "$ARGS" >&2
exit 2"#,
            );
            // Set blocked vars only for assertions if absent; avoid mutating process env unsafely.
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            let resp = router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "You are a secretary.".into(),
                    user_prompt: "hello-stdin".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    claude_config_dir: Some("/tmp/custom-claude".into()),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(resp.provider, ProviderKind::ClaudeCli);
            assert_eq!(resp.model, "claude-sonnet-test");
            assert_eq!(resp.text, "OK:hello-stdin|cfg=/tmp/custom-claude");
            assert!(!resp.dry_run);
            cleanup(&script);
        }

        #[test]
        fn claude_cli_redacts_secrets_in_error_response() {
            let script = make_stub_script(
                "err",
                r#"cat >/dev/null
printf '{"is_error":true,"result":"auth failed api_key: super-secret-value-12345"}\n'
exit 0"#,
            );
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            let err = router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "sys".into(),
                    user_prompt: "ping".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    ..Default::default()
                })
                .unwrap_err();
            let msg = err.to_string();
            assert!(matches!(err, AiError::Cli { .. }), "{msg}");
            assert!(!msg.contains("super-secret-value-12345"), "{msg}");
            cleanup(&script);
        }

        #[test]
        fn claude_cli_times_out_and_reaps_child() {
            let script = make_stub_script("timeout", "sleep 30 &\nexec sleep 30");
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            let start = Instant::now();
            let err = router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "sys".into(),
                    user_prompt: "slow".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    timeout_secs: Some(1),
                    ..Default::default()
                })
                .unwrap_err();
            assert!(
                matches!(
                    err,
                    AiError::Timeout {
                        provider: "claude-cli",
                        timeout_secs: 1
                    }
                ),
                "{err}"
            );
            assert!(start.elapsed() < Duration::from_secs(10));
            cleanup(&script);
        }

        #[test]
        fn probe_claude_cli_parses_trailing_garbage_json() {
            let script = make_stub_script(
                "probe",
                r#"if [ "${1:-}" = "--version" ]; then
  printf '2.1.354 (Claude Code)\n'
  exit 0
fi
if [ "${1:-}" = "auth" ] && [ "${2:-}" = "status" ]; then
  printf '{"loggedIn":true,"authMethod":"oauth"}\nB \n'
  exit 0
fi
exit 1"#,
            );
            let status = probe_claude_cli_with_bin(&script.to_string_lossy(), None);
            assert!(status.available);
            assert_eq!(status.version.as_deref(), Some("2.1.354 (Claude Code)"));
            assert!(status.logged_in);
            assert_eq!(status.auth_method.as_deref(), Some("oauth"));
            cleanup(&script);
        }

        #[test]
        fn claude_cli_falls_back_when_safe_mode_unknown() {
            let script = make_stub_script(
                "fallback",
                r#"cat >/dev/null
case "$*" in
  *"--safe-mode"*)
    printf "error: unknown option '--safe-mode'\n" >&2
    exit 1
    ;;
  *"--disable-slash-commands"*"--strict-mcp-config"*"--setting-sources"*)
    printf '{"is_error":false,"result":"FALLBACK_OK"}\n'
    exit 0
    ;;
esac
exit 2"#,
            );
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            let resp = router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "sys".into(),
                    user_prompt: "hi".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(resp.text, "FALLBACK_OK");
            assert_eq!(resp.provider, ProviderKind::ClaudeCli);
            cleanup(&script);
        }

        #[test]
        fn claude_cli_uses_private_0600_prompt_file_and_cleans_up() {
            let marker = std::env::temp_dir().join(format!(
                "jeo-bot-prompt-path-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            let script = make_stub_script(
                "pfile",
                &format!(
                    r#"set -eu
cat >/dev/null
PFILE=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--system-prompt-file" ]; then
    shift
    PFILE="$1"
    break
  fi
  shift
done
if [ -z "$PFILE" ] || [ ! -f "$PFILE" ]; then
  printf 'missing --system-prompt-file\n' >&2
  exit 2
fi
PERM=$(stat -c '%a' "$PFILE" 2>/dev/null || stat -f '%Lp' "$PFILE")
printf '%s\n' "$PFILE" > "{}"
printf '{{"is_error":false,"result":"PERM=%s"}}\n' "$PERM"
"#,
                    marker.display()
                ),
            );
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            let resp = router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "Secret system prompt content".into(),
                    user_prompt: "hi".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(resp.text, "PERM=600");
            let recorded = fs::read_to_string(&marker).unwrap();
            let recorded_path = Path::new(recorded.trim());
            assert!(
                !recorded_path.exists(),
                "temp prompt file must be removed after completion: {}",
                recorded_path.display()
            );
            let _ = fs::remove_file(&marker);

            // Also verify cleanup on error exit
            let err_marker = std::env::temp_dir().join(format!(
                "jeo-bot-prompt-err-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            let err_script = make_stub_script(
                "pfile-err",
                &format!(
                    r#"cat >/dev/null
while [ $# -gt 0 ]; do
  if [ "$1" = "--system-prompt-file" ]; then
    shift
    printf '%s\n' "$1" > "{}"
    break
  fi
  shift
done
printf 'boom\n' >&2
exit 3"#,
                    err_marker.display()
                ),
            );
            let err_router = AiRouter::with_claude_bin(err_script.to_string_lossy());
            assert!(err_router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "Error path prompt".into(),
                    user_prompt: "hi".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    ..Default::default()
                })
                .is_err());
            let err_recorded = fs::read_to_string(&err_marker).unwrap();
            assert!(!Path::new(err_recorded.trim()).exists());
            let _ = fs::remove_file(&err_marker);
            cleanup(&err_script);
            cleanup(&script);
        }

        #[test]
        fn sweep_stale_prompt_files_removes_dead_pid_and_expired_keeps_current_pid() {
            let dir = std::env::temp_dir().join(format!(
                "jeo-bot-sweep-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            fs::create_dir_all(&dir).unwrap();
            let my_pid = std::process::id();
            let dead_file = dir.join("prompt-999999-dead.txt");
            let legacy_file = dir.join("sys-old123.txt");
            let live_file = dir.join(format!("prompt-{my_pid}-live.txt"));
            fs::write(&dead_file, "secret dead").unwrap();
            fs::write(&legacy_file, "secret legacy").unwrap();
            fs::write(&live_file, "secret live").unwrap();

            // First sweep with 1h max_age removes dead-PID file while keeping legacy & current PID
            sweep_stale_prompt_files(&dir, Duration::from_secs(3600));
            assert!(!dead_file.exists(), "dead-PID prompt file must be swept");
            assert!(live_file.exists(), "current-PID prompt file must be kept");

            // Sweep with 0s max_age removes expired legacy sys-*.txt while keeping current PID
            std::thread::sleep(Duration::from_millis(20));
            sweep_stale_prompt_files(&dir, Duration::ZERO);
            assert!(
                !legacy_file.exists(),
                "expired legacy sys-* file must be swept"
            );
            assert!(live_file.exists(), "current-PID prompt file must be kept");
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn unset_jeo_bot_home_uses_shared_tmp_dir_and_sweeps_stale_files() {
            let fake_home = std::env::temp_dir().join(format!(
                "jeo-bot-shared-home-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            let resolved = resolve_prompt_tmp_dir(None, Some(fake_home.clone().into_os_string()));
            assert_eq!(resolved, fake_home.join(".jeo-bot").join("tmp"));
            assert!(
                !resolved
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains(&std::process::id().to_string()),
                "shared temp dir must not include PID"
            );
            let fallback = resolve_prompt_tmp_dir(None, None);
            assert_eq!(fallback, std::env::temp_dir().join("jeo-bot-tmp"));
            // Tests with a fake agent never write to the home of the person who runs them.
            let own = std::env::var_os("JEO_BOT_HOME").map(|h| PathBuf::from(h).join("tmp"));
            assert_eq!(prompt_tmp_dir(), own.unwrap_or(fallback));

            fs::create_dir_all(&resolved).unwrap();
            let stale = resolved.join("prompt-999999-leftover.txt");
            fs::write(&stale, "old secret memory").unwrap();

            let fresh_path = {
                let pf = PrivatePromptFile::create_in_dir(&resolved, "fresh secret").unwrap();
                assert!(!stale.exists(), "stale dead-PID file must be swept");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let dir_mode = fs::metadata(&resolved).unwrap().permissions().mode() & 0o777;
                    let file_mode = fs::metadata(pf.path()).unwrap().permissions().mode() & 0o777;
                    assert_eq!(dir_mode, 0o700);
                    assert_eq!(file_mode, 0o600);
                }
                pf.path().to_path_buf()
            };
            assert!(!fresh_path.exists(), "Drop must remove fresh prompt file");
            let _ = fs::remove_dir_all(&fake_home);
        }

        #[test]
        fn claude_cli_serializes_multi_turn_history_on_stdin() {
            let script = make_stub_script(
                "multiturn",
                r#"set -eu
cat > "${0%/*}/prompt"
echo '{"is_error":false,"result":"ok","modelUsage":{"claude-sonnet-test":{}}}'
"#,
            );
            let router = AiRouter::with_claude_bin(script.to_string_lossy());
            router
                .complete(&ChatRequest {
                    bot_slug: "sec".into(),
                    system_prompt: "You are concise.".into(),
                    user_prompt: "What is my codename?".into(),
                    provider: Some(ProviderKind::ClaudeCli),
                    messages: Some(vec![
                        ChatMessage {
                            role: "user".into(),
                            content: "My codename is ZEBRA-42".into(),
                        },
                        ChatMessage {
                            role: "assistant".into(),
                            content: "Noted".into(),
                        },
                        ChatMessage {
                            role: "user".into(),
                            content: "What is my codename?".into(),
                        },
                    ]),
                    ..Default::default()
                })
                .unwrap();
            let prompt = fs::read_to_string(script.with_file_name("prompt")).unwrap();
            for part in [
                "<conversation-history>",
                "<turn role=\"user\">\nMy codename is ZEBRA-42\n</turn>",
                "<turn role=\"assistant\">\nNoted\n</turn>",
                "</conversation-history>\n\nWhat is my codename?",
            ] {
                assert!(prompt.contains(part), "{prompt}");
            }
            cleanup(&script);
        }
    }

    #[test]
    fn build_claude_cli_stdin_prompt_escapes_closing_tags_and_handles_single_turn() {
        let single = ChatRequest {
            user_prompt: "solo".into(),
            messages: Some(vec![ChatMessage {
                role: "user".into(),
                content: "solo".into(),
            }]),
            ..Default::default()
        };
        assert_eq!(build_claude_cli_stdin_prompt(&single), "solo");

        let multi = ChatRequest {
            user_prompt: "latest".into(),
            messages: Some(vec![
                ChatMessage {
                    role: "system".into(),
                    content: "ignored-system".into(),
                },
                ChatMessage {
                    role: "user".into(),
                    content: "sneak </turn> </CONVERSATION-HISTORY>".into(),
                },
                ChatMessage {
                    role: "assistant".into(),
                    content: "ok".into(),
                },
                ChatMessage {
                    role: "user".into(),
                    content: "latest".into(),
                },
            ]),
            ..Default::default()
        };
        let rendered = build_claude_cli_stdin_prompt(&multi);
        assert!(!rendered.contains("ignored-system"));
        assert!(rendered.contains("&lt;/turn>"));
        assert!(rendered.contains("&lt;/CONVERSATION-HISTORY>"));
        assert!(rendered.ends_with("</conversation-history>\n\nlatest"));
    }

    #[test]
    fn a_live_request_without_any_ai_fails_and_gives_no_sample_text() {
        let no_env = |_: &str| false;
        let req = ChatRequest {
            bot_slug: "np".into(),
            ..Default::default()
        };
        assert!(matches!(
            AiRouter::resolve_provider_checked_with_env(&req, no_env),
            Err(AiError::NoProviderConfigured(ref slug)) if slug == "np"
        ));
        let dry = ChatRequest {
            dry_run: true,
            ..req.clone()
        };
        assert_eq!(
            AiRouter::resolve_provider_checked_with_env(&dry, no_env).unwrap(),
            ProviderKind::Mock
        );
        let explicit = ChatRequest {
            provider: Some(ProviderKind::Mock),
            ..req
        };
        assert_eq!(
            AiRouter::resolve_provider_checked_with_env(&explicit, no_env).unwrap(),
            ProviderKind::Mock
        );
    }

    #[test]
    fn is_retryable_cli_error_raw_matches_credit_balance_variants() {
        assert!(is_retryable_cli_error_raw("Credit balance too low"));
        assert!(is_retryable_cli_error_raw("Credit balance is too low"));
        assert!(is_retryable_cli_error_raw("credit balance exhausted"));
        assert!(!is_retryable_cli_error_raw("invalid json syntax"));
    }

    fn spawn_capture_http(
        response_body: String,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>>,
        thread::JoinHandle<()>,
    ) {
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(None));
        let cap_c = Arc::clone(&captured);
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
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
                                    if let Ok(val) =
                                        serde_json::from_slice::<serde_json::Value>(&buf[end..])
                                    {
                                        *cap_c.lock().unwrap() = Some(val);
                                    }
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                    response_body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        (format!("http://{addr}"), captured, handle)
    }

    #[test]
    fn openai_reasoning_model_classifier() {
        for m in [
            "o1",
            "o1-mini",
            "o1-preview",
            "o3",
            "o3-mini",
            "o4",
            "o4-mini",
            "o3.1",
            "o4_preview",
            "O3-MINI",
            "gpt-5",
            "gpt-5-mini",
            "gpt-5-codex",
            "codex-mini",
            "codex-1",
            "openai/o3-mini",
        ] {
            assert!(is_openai_reasoning_model(m), "expected reasoning: {m}");
        }
        for m in [
            "gpt-4o",
            "gpt-4o-mini",
            "gpt-4.1",
            "gpt-3.5-turbo",
            "gpt-5-chat",
            "gpt-5-chat-latest",
            "gpt-50",
            "o10",
            "claude-sonnet-4",
        ] {
            assert!(!is_openai_reasoning_model(m), "expected standard: {m}");
        }
    }

    #[test]
    fn anthropic_thinking_budget_temp_omission_and_text_block_extraction() {
        let router = AiRouter::new();
        let body_resp = json!({
            "content": [
                { "type": "thinking", "thinking": "internal chain" },
                { "type": "redacted_thinking", "data": "abc" },
                { "type": "text", "text": "final answer" }
            ]
        })
        .to_string();

        // High with no max_tokens -> budget 10240, max_tokens 14336, no temperature
        let (url, cap, h) = spawn_capture_http(body_resp.clone());
        let (tx, rx) = mpsc::channel();
        let resp = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "think".into(),
                    model: Some("claude-sonnet-4-20250514".into()),
                    temperature: Some(0.5),
                    thinking: Some(ThinkingLevel::High),
                    progress_tx: Some(tx),
                    ..Default::default()
                },
                &url,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent = cap.lock().unwrap().clone().unwrap();
        assert_eq!(sent["thinking"]["type"], "enabled");
        assert_eq!(sent["thinking"]["budget_tokens"], 10240);
        assert_eq!(sent["max_tokens"], 14336);
        assert!(sent.get("temperature").is_none());
        assert_eq!(resp.text, "final answer");
        assert_eq!(resp.thinking_level, Some(ThinkingLevel::High));
        assert!(resp.thinking_note.is_none());
        assert!(matches!(
            rx.try_recv().unwrap(),
            TaskProgressSignal::Stage { stage, .. } if stage == "calling_provider"
        ));
        let _ = h.join();

        // Max on default current model (claude-sonnet-4-6) uses adaptive thinking + output_config.effort
        let (url2, cap2, h2) = spawn_capture_http(body_resp.clone());
        let resp2 = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "think".into(),
                    max_tokens: Some(2048),
                    temperature: Some(0.7),
                    thinking: Some(ThinkingLevel::Max),
                    ..Default::default()
                },
                &url2,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent2 = cap2.lock().unwrap().clone().unwrap();
        assert_eq!(sent2["model"], "claude-sonnet-4-6");
        assert_eq!(sent2["thinking"]["type"], "adaptive");
        assert_eq!(sent2["output_config"]["effort"], "max");
        assert!(sent2["thinking"].get("budget_tokens").is_none());
        assert_eq!(sent2["max_tokens"], 2048);
        assert!(sent2.get("temperature").is_none());
        assert_eq!(resp2.thinking_level, Some(ThinkingLevel::Max));
        let _ = h2.join();

        // Auto on current Opus 4.7 omits both thinking and output_config
        let (url_auto, cap_auto, h_auto) = spawn_capture_http(body_resp.clone());
        let resp_auto = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hello".into(),
                    model: Some("claude-opus-4-7".into()),
                    temperature: Some(0.4),
                    thinking: Some(ThinkingLevel::Auto),
                    ..Default::default()
                },
                &url_auto,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent_auto = cap_auto.lock().unwrap().clone().unwrap();
        assert!(sent_auto.get("thinking").is_none());
        assert!(sent_auto.get("output_config").is_none());
        assert_eq!(sent_auto["temperature"], 0.4);
        assert_eq!(resp_auto.thinking_level, Some(ThinkingLevel::Auto));
        let _ = h_auto.join();

        // Low on legacy Claude 3.7 with max_tokens=1024 -> disabled, effective Off, temperature kept
        let (url3, cap3, h3) = spawn_capture_http(body_resp.clone());
        let resp3 = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "think".into(),
                    model: Some("claude-3-7-sonnet-20250219".into()),
                    max_tokens: Some(1024),
                    temperature: Some(0.2),
                    thinking: Some(ThinkingLevel::Low),
                    ..Default::default()
                },
                &url3,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent3 = cap3.lock().unwrap().clone().unwrap();
        assert!(sent3.get("thinking").is_none());
        assert_eq!(sent3["temperature"], 0.2);
        assert_eq!(resp3.thinking_level, Some(ThinkingLevel::Off));
        assert!(resp3.thinking_note.is_some());
        let _ = h3.join();

        // Legacy Claude 4.5 Max with max_tokens=2048 -> clamped budget_tokens 2047
        let (url4, cap4, h4) = spawn_capture_http(body_resp.clone());
        let resp4 = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "think".into(),
                    model: Some("claude-sonnet-4-5-20250929".into()),
                    max_tokens: Some(2048),
                    thinking: Some(ThinkingLevel::Max),
                    ..Default::default()
                },
                &url4,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent4 = cap4.lock().unwrap().clone().unwrap();
        assert_eq!(sent4["thinking"]["type"], "enabled");
        assert_eq!(sent4["thinking"]["budget_tokens"], 2047);
        assert!(sent4.get("output_config").is_none());
        assert!(resp4.thinking_note.as_deref().unwrap().contains("clamped"));
        let _ = h4.join();

        // Explicit High on claude-sonnet-5 uses adaptive thinking + output_config.effort
        let (url5, cap5, h5) = spawn_capture_http(body_resp);
        let resp5 = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "think".into(),
                    model: Some("claude-sonnet-5".into()),
                    thinking: Some(ThinkingLevel::High),
                    ..Default::default()
                },
                &url5,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent5 = cap5.lock().unwrap().clone().unwrap();
        assert_eq!(sent5["thinking"]["type"], "adaptive");
        assert_eq!(sent5["output_config"]["effort"], "high");
        assert!(sent5["thinking"].get("budget_tokens").is_none());
        assert_eq!(resp5.thinking_level, Some(ThinkingLevel::High));
        let _ = h5.join();
    }

    #[test]
    fn openai_reasoning_vs_standard_thinking_mapping() {
        let router = AiRouter::new();
        let ok = json!({ "choices": [{ "message": { "content": "ok" } }] }).to_string();

        // Reasoning model with Max -> clamped to high, max_completion_tokens, no temperature
        let (url, cap, h) = spawn_capture_http(ok.clone());
        let resp = router
            .complete_openai_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "solve".into(),
                    model: Some("o3-mini".into()),
                    max_tokens: Some(2048),
                    temperature: Some(0.5),
                    thinking: Some(ThinkingLevel::Max),
                    ..Default::default()
                },
                &url,
                "sk-openai-test-key",
            )
            .unwrap();
        let sent = cap.lock().unwrap().clone().unwrap();
        assert_eq!(sent["reasoning_effort"], "high");
        assert_eq!(sent["max_completion_tokens"], 2048);
        assert!(sent.get("max_tokens").is_none());
        assert!(sent.get("temperature").is_none());
        assert_eq!(resp.thinking_level, Some(ThinkingLevel::High));
        assert_eq!(
            resp.thinking_note.as_deref(),
            Some("clamped thinking max -> high for openai")
        );
        let _ = h.join();

        // Reasoning model with Off -> reasoning_effort omitted, honest Auto + note
        let (url_off, cap_off, h_off) = spawn_capture_http(ok.clone());
        let resp_off = router
            .complete_openai_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "solve".into(),
                    model: Some("o3-mini".into()),
                    thinking: Some(ThinkingLevel::Off),
                    ..Default::default()
                },
                &url_off,
                "sk-openai-test-key",
            )
            .unwrap();
        let sent_off = cap_off.lock().unwrap().clone().unwrap();
        assert!(sent_off.get("reasoning_effort").is_none());
        assert_eq!(resp_off.thinking_level, Some(ThinkingLevel::Auto));
        assert!(resp_off
            .thinking_note
            .as_deref()
            .unwrap()
            .contains("cannot disable reasoning"));
        let _ = h_off.join();

        // Standard model with High -> reasoning_effort omitted, max_tokens + temperature kept, honest Off + note
        let (url2, cap2, h2) = spawn_capture_http(ok);
        let resp2 = router
            .complete_openai_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    model: Some("gpt-4o-mini".into()),
                    max_tokens: Some(512),
                    temperature: Some(0.3),
                    thinking: Some(ThinkingLevel::High),
                    ..Default::default()
                },
                &url2,
                "sk-openai-test-key",
            )
            .unwrap();
        let sent2 = cap2.lock().unwrap().clone().unwrap();
        assert!(sent2.get("reasoning_effort").is_none());
        assert_eq!(sent2["max_tokens"], 512);
        assert_eq!(sent2["temperature"], 0.3);
        assert_eq!(resp2.thinking_level, Some(ThinkingLevel::Off));
        assert_eq!(
            resp2.thinking_note.as_deref(),
            Some("model 'gpt-4o-mini' does not support reasoning_effort; omitted (effective: off)")
        );
        let _ = h2.join();
    }

    #[test]
    fn gemini_thinking_config_and_thought_part_skipping() {
        let router = AiRouter::new();
        let ok = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "thought": true, "text": "scratchpad" },
                        { "text": "visible reply" }
                    ]
                }
            }]
        })
        .to_string();

        for (lvl, expected_budget) in [
            (ThinkingLevel::Off, Some(0)),
            (ThinkingLevel::Low, Some(1024)),
            (ThinkingLevel::Medium, Some(4096)),
            (ThinkingLevel::High, Some(8192)),
            (ThinkingLevel::Max, Some(24576)),
            (ThinkingLevel::Auto, None),
        ] {
            let (url, cap, h) = spawn_capture_http(ok.clone());
            let resp = router
                .complete_gemini_with_target(
                    &router.agent_for_request("http://127.0.0.1", Some(5)),
                    &ChatRequest {
                        bot_slug: "b".into(),
                        user_prompt: "hi".into(),
                        thinking: Some(lvl),
                        ..Default::default()
                    },
                    &url,
                    "gm-test-key",
                )
                .unwrap();
            let sent = cap.lock().unwrap().clone().unwrap();
            if let Some(b) = expected_budget {
                assert_eq!(
                    sent["generationConfig"]["thinkingConfig"]["thinkingBudget"],
                    b
                );
            } else {
                assert!(
                    sent.get("generationConfig")
                        .and_then(|g| g.get("thinkingConfig"))
                        .is_none(),
                    "auto must omit thinkingConfig"
                );
            }
            assert_eq!(resp.text, "visible reply");
            assert_eq!(resp.thinking_level, Some(lvl));
            let _ = h.join();
        }
    }

    #[test]
    fn ollama_v1_omits_unsupported_think_field_and_reports_honestly() {
        let router = AiRouter::new();
        let ok = json!({ "choices": [{ "message": { "content": "ok" } }] }).to_string();
        for lvl in ThinkingLevel::ALL {
            let (url, cap, h) = spawn_capture_http(ok.clone());
            let resp = router
                .complete_ollama_with_target(
                    &router.agent_for_request("http://127.0.0.1", Some(5)),
                    &ChatRequest {
                        bot_slug: "b".into(),
                        user_prompt: "hi".into(),
                        thinking: Some(lvl),
                        ..Default::default()
                    },
                    &url,
                )
                .unwrap();
            let sent = cap.lock().unwrap().clone().unwrap();
            assert!(
                sent.get("think").is_none(),
                "Ollama /v1/chat/completions must not send unsupported think field"
            );
            assert_eq!(resp.thinking_level, Some(ThinkingLevel::Auto));
            if lvl == ThinkingLevel::Auto {
                assert!(resp.thinking_note.is_none());
            } else {
                assert!(resp
                    .thinking_note
                    .as_deref()
                    .unwrap_or("")
                    .contains("does not support native thinking toggle"));
            }
            let _ = h.join();
        }
    }

    #[cfg(unix)]
    #[test]
    fn claude_cli_effort_flag_probe_and_degradation_retry() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-effort-test-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();

        let stub_effort = dir.join("claude-effort");
        fs::write(
            &stub_effort,
            r#"#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "2.2.0"; exit 0; fi
if [ "${1:-}" = "auth" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
if [ "${1:-}" = "--help" ]; then echo "  --effort <level>  reasoning effort"; exit 0; fi
cat >/dev/null
printf '{"is_error":false,"result":"ARGS=%s"}\n' "$*"
"#,
        )
        .unwrap();
        fs::set_permissions(&stub_effort, fs::Permissions::from_mode(0o755)).unwrap();

        let status = probe_claude_cli_with_bin(&stub_effort.to_string_lossy(), None);
        assert!(status.supports_effort);

        let router = AiRouter::with_claude_bin(stub_effort.to_string_lossy());
        let resp = router
            .complete(&ChatRequest {
                bot_slug: "b".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::ClaudeCli),
                thinking: Some(ThinkingLevel::High),
                ..Default::default()
            })
            .unwrap();
        assert!(resp.text.contains("--effort high"), "{}", resp.text);
        assert_eq!(resp.thinking_level, Some(ThinkingLevel::High));
        assert!(resp.thinking_note.is_none());

        let resp_off = router
            .complete(&ChatRequest {
                bot_slug: "b".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::ClaudeCli),
                thinking: Some(ThinkingLevel::Off),
                ..Default::default()
            })
            .unwrap();
        assert!(!resp_off.text.contains("--effort"), "{}", resp_off.text);
        assert_eq!(resp_off.thinking_level, Some(ThinkingLevel::Auto));
        assert!(resp_off
            .thinking_note
            .as_deref()
            .unwrap_or("")
            .contains("cannot disable thinking"));

        // Degradation retry when --effort is unrecognized
        let stub_old = dir.join("claude-old");
        fs::write(
            &stub_old,
            r#"#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "1.0.0"; exit 0; fi
if [ "${1:-}" = "auth" ]; then echo '{"loggedIn":true}'; exit 0; fi
if [ "${1:-}" = "--help" ]; then echo "no effort flag"; exit 0; fi
cat >/dev/null
case "$*" in
  *"--effort"*)
    printf "error: unrecognized option '--effort'\n" >&2
    exit 1
    ;;
esac
printf '{"is_error":false,"result":"DEGRADED_OK"}\n'
"#,
        )
        .unwrap();
        fs::set_permissions(&stub_old, fs::Permissions::from_mode(0o755)).unwrap();

        let status_old = probe_claude_cli_with_bin(&stub_old.to_string_lossy(), None);
        assert!(!status_old.supports_effort);

        let router_old = AiRouter::with_claude_bin(stub_old.to_string_lossy());
        let resp_deg = router_old
            .complete(&ChatRequest {
                bot_slug: "b".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::ClaudeCli),
                thinking: Some(ThinkingLevel::Max),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(resp_deg.text, "DEGRADED_OK");
        assert_eq!(resp_deg.thinking_level, Some(ThinkingLevel::Auto));
        assert_eq!(
            resp_deg.thinking_note.as_deref(),
            Some("claude-cli rejected --effort max; retried without --effort (effective: auto)")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn anthropic_off_reports_honestly_on_think_by_default_models() {
        assert!(is_anthropic_default_thinking_model("claude-opus-5-6"));
        assert!(is_anthropic_default_thinking_model("claude-sonnet-5"));
        assert!(is_anthropic_default_thinking_model("claude-haiku-5-5"));
        assert!(is_anthropic_default_thinking_model("claude-fable-5"));
        assert!(!is_anthropic_default_thinking_model("claude-haiku-5-0"));
        assert!(!is_anthropic_default_thinking_model("claude-sonnet-4-6"));
        assert!(!is_anthropic_default_thinking_model("claude-opus-4-7"));

        let router = AiRouter::new();
        let body_resp = json!({
            "content": [{ "type": "text", "text": "ok" }]
        })
        .to_string();

        for model in [
            "claude-sonnet-5",
            "claude-opus-5-6",
            "claude-haiku-5-5",
            "claude-fable-5",
        ] {
            let (url, cap, h) = spawn_capture_http(body_resp.clone());
            let resp = router
                .complete_anthropic_with_target(
                    &router.agent_for_request("http://127.0.0.1", Some(5)),
                    &ChatRequest {
                        bot_slug: "b".into(),
                        user_prompt: "hi".into(),
                        model: Some(model.into()),
                        thinking: Some(ThinkingLevel::Off),
                        ..Default::default()
                    },
                    &url,
                    "sk-ant-test-key",
                )
                .unwrap();
            let sent = cap.lock().unwrap().clone().unwrap();
            assert!(sent.get("thinking").is_none());
            assert_eq!(resp.thinking_level, Some(ThinkingLevel::Auto));
            assert!(resp
                .thinking_note
                .as_deref()
                .unwrap_or("")
                .contains("thinks by default"));
            let _ = h.join();
        }

        let (url_old, cap_old, h_old) = spawn_capture_http(body_resp);
        let resp_old = router
            .complete_anthropic_with_target(
                &router.agent_for_request("http://127.0.0.1", Some(5)),
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    model: Some("claude-sonnet-4-6".into()),
                    thinking: Some(ThinkingLevel::Off),
                    ..Default::default()
                },
                &url_old,
                "sk-ant-test-key",
            )
            .unwrap();
        let sent_old = cap_old.lock().unwrap().clone().unwrap();
        assert!(sent_old.get("thinking").is_none());
        assert_eq!(resp_old.thinking_level, Some(ThinkingLevel::Off));
        assert!(resp_old.thinking_note.is_none());
        let _ = h_old.join();
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_bounded_timeout_kills_background_grandchild_process_group() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-pgid-test-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("grandchild-survived");
        let script = dir.join("forker.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n(sleep 2 && touch '{}') &\nwait\n",
                sentinel.to_string_lossy()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let env = build_bot_child_env(&std::env::vars().collect(), &BTreeMap::new());
        let res = run_cli_bounded(
            "test-cli",
            &script.to_string_lossy(),
            &[],
            &env,
            Some(&dir),
            None,
            1,
        );
        assert!(matches!(res, Err(AiError::Timeout { .. })));
        thread::sleep(Duration::from_millis(2500));
        assert!(
            !sentinel.exists(),
            "orphaned grandchild survived timeout and created sentinel"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_term_ignoring_grandchild_process_group() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-lb-term-ignore-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("late_grandchild.txt");
        let script = dir.join("term_ignore.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n(trap '' TERM; sleep 2; echo LATE > '{}') &\nsleep 10\n",
                sentinel.to_string_lossy()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let env = build_bot_child_env(&std::env::vars().collect(), &BTreeMap::new());
        let res = run_cli_bounded(
            "test-cli",
            &script.to_string_lossy(),
            &[],
            &env,
            Some(&dir),
            None,
            1,
        );
        assert!(matches!(res, Err(AiError::Timeout { .. })));
        thread::sleep(Duration::from_millis(2500));
        assert!(
            !sentinel.exists(),
            "TERM-ignoring grandchild survived timeout and created sentinel"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn signal_process_group_terminates_live_group_and_handles_missing_pgid() {
        use std::os::unix::process::CommandExt;

        assert!(!signal_process_group(0, "TERM"));
        assert!(signal_process_group(999_999, "0"));

        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-signal-pgid-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sentinel = dir.join("survived.txt");
        let script = format!(
            "(trap '' TERM; sleep 1.5; echo ALIVE > '{}') &\nsleep 10\n",
            sentinel.to_string_lossy()
        );
        let mut child = Command::new("/bin/sh")
            .process_group(0)
            .args(["-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        thread::sleep(Duration::from_millis(150));
        assert!(
            signal_process_group(pid, "KILL"),
            "signal_process_group(KILL) should succeed for live group {pid}"
        );
        let _ = child.wait();
        thread::sleep(Duration::from_millis(2000));
        assert!(
            !sentinel.exists(),
            "process group grandchild survived signal_process_group(KILL)"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_binary_returns_not_installed_and_post_spawn_failure_is_non_retryable() {
        assert!(!is_retryable_cli_error_raw("Token usage: 1200 tokens"));
        let env = BTreeMap::new();
        let missing = run_cli_bounded(
            "agy-cli",
            "/nonexistent-jeo-bot-binary-check-l1",
            &[],
            &env,
            None,
            None,
            2,
        );
        assert!(
            matches!(missing, Err(AiError::NotInstalled { .. })),
            "expected NotInstalled for missing binary, got {:?}",
            missing.err()
        );
        #[cfg(unix)]
        {
            let id = jeo_bot_store::random_hex(6).unwrap();
            let dir = std::env::temp_dir().join(format!("jeo-bot-l1-fail-{id}"));
            fs::create_dir_all(&dir).unwrap();
            let res = run_cli_bounded(
                "agy-cli",
                "/bin/sh",
                &[
                    "-c".to_string(),
                    "echo 'command not found: pnpm' >&2; exit 1".to_string(),
                ],
                &env,
                Some(&dir),
                None,
                2,
            );
            let out = res.expect("spawned process must return Ok(CliOutput)");
            assert!(!out.status.success());
            assert!(String::from_utf8_lossy(&out.stderr).contains("command not found: pnpm"));
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn n2_ollama_host_normalization_slow_reply_and_stopped_error_never_mock() {
        use std::io::{Read, Write};

        assert_eq!(
            normalize_ollama_host("127.0.0.1:11434"),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            normalize_ollama_host("  http://localhost:11434  "),
            "http://localhost:11434"
        );
        assert!(default_ollama_base_url_from_env(Some("169.254.169.254:11434")).is_none());
        assert_eq!(
            default_ollama_base_url_from_env(Some("127.0.0.1:11434")).as_deref(),
            Some("http://127.0.0.1:11434")
        );

        let closed_port = 1; // no program gets this port when it asks for any

        // 1. Stopped Ollama + no other provider -> real error (never Mock!)
        let mut env_stopped = BTreeMap::new();
        env_stopped.insert(
            "OLLAMA_HOST".into(),
            format!("http://127.0.0.1:{closed_port}"),
        );
        let router_stopped = AiRouter::with_timeout(2)
            .with_test_loopback(true)
            .with_test_env(env_stopped);
        let err_stopped = router_stopped
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                dry_run: false,
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            matches!(
                err_stopped,
                AiError::Http {
                    provider: "ollama",
                    ..
                }
            ),
            "expected real ollama HTTP error, got {err_stopped:?}"
        );

        // 2. Scheme-less OLLAMA_HOST=127.0.0.1:<closed> -> normalized & real error (never Mock!)
        let mut env_schemeless = BTreeMap::new();
        env_schemeless.insert("OLLAMA_HOST".into(), format!("127.0.0.1:{closed_port}"));
        let router_schemeless = AiRouter::with_timeout(2)
            .with_test_loopback(true)
            .with_test_env(env_schemeless);
        let err_sl = router_schemeless
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                dry_run: false,
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            matches!(
                err_sl,
                AiError::Http {
                    provider: "ollama",
                    ..
                }
            ),
            "expected real ollama HTTP error for scheme-less host, got {err_sl:?}"
        );

        // 3. 400ms slow loopback Ollama -> returns real reply (not Mock, not timed out by 250ms probe!)
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = srv.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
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
                                            if k.trim().eq_ignore_ascii_case("content-length") {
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
                thread::sleep(Duration::from_millis(400));
                let body = r#"{"choices":[{"message":{"content":"slow-ollama-real-reply"}}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        let mut env_slow = BTreeMap::new();
        env_slow.insert("OLLAMA_HOST".into(), format!("127.0.0.1:{port}"));
        let router_slow = AiRouter::with_timeout(5)
            .with_test_loopback(true)
            .with_test_env(env_slow);
        let resp_slow = router_slow
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                dry_run: false,
                ..Default::default()
            })
            .unwrap();
        handle.join().unwrap();
        assert_eq!(resp_slow.provider, ProviderKind::Ollama);
        assert_eq!(resp_slow.text, "slow-ollama-real-reply");
        assert!(!resp_slow.dry_run);
    }

    #[test]
    fn llama_cpp_and_vllm_completion_auth_and_reasoning_fallback() {
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let seen_reqs = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_clone = std::sync::Arc::clone(&seen_reqs);
        let handle = thread::spawn(move || {
            let responses = [
                r#"{"choices":[{"message":{"content":"llama-keyless-ok"}}]}"#,
                r#"{"choices":[{"message":{"content":"","reasoning_content":"vllm-reasoning-ok"}}]}"#,
            ];
            for body in responses {
                if let Ok((mut stream, _)) = srv.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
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
                                                if k.trim().eq_ignore_ascii_case("content-length") {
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
                    seen_clone
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&req_bytes).to_string());
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                }
            }
        });

        // 1. Keyless llama-cpp with scheme-less base URL auto-normalizes /v1/chat/completions
        let mut env_llama = BTreeMap::new();
        env_llama.insert("LLAMA_CPP_BASE_URL".into(), format!("127.0.0.1:{port}"));
        let ai_llama = AiRouter::with_timeout(5)
            .with_test_loopback(true)
            .with_test_env(env_llama);
        let r1 = ai_llama
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                dry_run: false,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(r1.provider, ProviderKind::LlamaCpp);
        assert_eq!(r1.text, "llama-keyless-ok");

        // 2. vLLM with VLLM_API_KEY and reasoning_content fallback
        let mut env_vllm = BTreeMap::new();
        env_vllm.insert(
            "VLLM_BASE_URL".into(),
            format!("http://127.0.0.1:{port}/v1"),
        );
        env_vllm.insert("VLLM_API_KEY".into(), "vllm-test-token-999".into());
        let ai_vllm = AiRouter::with_timeout(5)
            .with_test_loopback(true)
            .with_test_env(env_vllm);
        let r2 = ai_vllm
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "think".into(),
                provider: Some(ProviderKind::Vllm),
                dry_run: false,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(r2.provider, ProviderKind::Vllm);
        assert_eq!(r2.text, "vllm-reasoning-ok");

        handle.join().unwrap();
        let reqs = seen_reqs.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].starts_with("POST /v1/chat/completions "));
        assert!(!reqs[0].to_ascii_lowercase().contains("authorization:"));
        assert!(reqs[1].starts_with("POST /v1/chat/completions "));
        assert!(reqs[1].contains("vllm-test-token-999"));
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_bounded_preserves_stdout_when_grandchild_holds_pipe_open() {
        let env = BTreeMap::new();
        let args = vec![
            "-c".to_string(),
            "printf 'DIRECT_CHILD_PAYLOAD\\n'; (sleep 30) & exit 0".to_string(),
        ];
        let start = Instant::now();
        let out = run_cli_bounded("test-cli", "/bin/sh", &args, &env, None, None, 5).unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "should reap grandchild promptly, took {:?}",
            start.elapsed()
        );
        assert!(out.status.success());
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("DIRECT_CHILD_PAYLOAD"),
            "expected preserved stdout, got {stdout:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_bounded_does_not_hang_if_setsid_grandchild_keeps_pipe() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-setsid-pipe-{}-{}",
            std::process::id(),
            jeo_bot_store::random_hex(4).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("grandchild.pid");
        let py_script = format!(
            "import os, sys, time\nsys.stdout.write('SETSID_PAYLOAD\\n')\nsys.stdout.flush()\npid = os.fork()\nif pid == 0:\n    os.setsid()\n    with open({:?}, 'w') as f:\n        f.write(str(os.getpid()))\n    time.sleep(10)\n",
            pid_file.to_string_lossy().to_string()
        );
        let env = BTreeMap::new();
        let args = vec!["-c".to_string(), py_script];
        let start = Instant::now();
        let out = run_cli_bounded("test-cli", "python3", &args, &env, None, None, 5).unwrap();
        let elapsed = start.elapsed();

        // Clean up the escaped setsid grandchild immediately so nothing lingers.
        if let Ok(raw_pid) = fs::read_to_string(&pid_file) {
            let trimmed = raw_pid.trim();
            if !trimmed.is_empty() {
                let _ = Command::new("/bin/kill")
                    .args(["-s", "KILL", "--", trimmed])
                    .status();
            }
        }
        let _ = fs::remove_dir_all(&dir);

        assert!(
            elapsed < Duration::from_secs(3),
            "run_cli_bounded must not hang waiting on reader join when setsid grandchild keeps pipe open; took {elapsed:?}"
        );
        assert!(out.status.success());
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("SETSID_PAYLOAD"),
            "expected accumulated StreamBuffer output, got {stdout:?}"
        );
    }

    #[test]
    fn direct_http_respects_req_timeout_secs_and_dedups_v1_v1beta_paths() {
        // 1. req.timeout_secs overrides AiRouter default timeout
        let slow_srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let slow_port = slow_srv.local_addr().unwrap().port();
        let slow_handle = thread::spawn(move || {
            // It never answers, and waits until the caller hangs up.
            if let Ok((mut stream, _)) = slow_srv.accept() {
                let mut buf = [0u8; 1024];
                while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
            }
        });
        let ai_slow = AiRouter::with_timeout(30).with_test_loopback(true);
        let agent = ai_slow.agent_for_request(&format!("http://127.0.0.1:{slow_port}"), Some(1));
        let start = Instant::now();
        let err = ai_slow
            .complete_openai_with_target(
                &agent,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(1),
                    ..Default::default()
                },
                &format!("http://127.0.0.1:{slow_port}"),
                "sk-test",
            )
            .unwrap_err();
        assert!(
            matches!(err, AiError::Timeout { .. }),
            "expected Timeout, got {err}"
        );
        assert!(start.elapsed() < Duration::from_secs(20));
        let _ = slow_handle.join();

        // 2. Verify /v1, /v1beta, and Ollama /v1 path deduplication across direct calls and probes
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let seen_paths = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = Arc::clone(&seen_paths);
        let srv_handle = thread::spawn(move || {
            let responses = [
                r#"{"content":[{"type":"text","text":"ant-ok"}]}"#,
                r#"{"candidates":[{"content":{"parts":[{"text":"gem-ok"}]}}]}"#,
                r#"{"models":[{"name":"qwen2.5"}]}"#,
                r#"{"choices":[{"message":{"content":"ollama-ok"}}]}"#,
            ];
            for body in responses {
                if let Ok((mut stream, _)) = srv.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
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
                                                if k.trim().eq_ignore_ascii_case("content-length") {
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
                    let first_line = String::from_utf8_lossy(&req_bytes)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    seen_clone.lock().unwrap().push(first_line);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                }
            }
        });
        let base_v1 = format!("http://127.0.0.1:{port}/v1");
        let base_v1beta = format!("http://127.0.0.1:{port}/v1beta");
        let ai = AiRouter::with_timeout(5).with_test_loopback(true);
        let a = ai.agent_for_request(&base_v1, Some(5));
        let req = ChatRequest {
            bot_slug: "sec".into(),
            user_prompt: "hi".into(),
            model: Some("gemini-2.5-flash".into()),
            timeout_secs: Some(5),
            ..Default::default()
        };
        assert_eq!(
            ai.complete_anthropic_with_target(&a, &req, &base_v1, "sk-ant-test")
                .unwrap()
                .text,
            "ant-ok"
        );
        assert_eq!(
            ai.complete_gemini_with_target(&a, &req, &base_v1beta, "gem-test")
                .unwrap()
                .text,
            "gem-ok"
        );
        assert!(crate::router::probe_ollama_models(&base_v1, 1000).0);
        assert_eq!(
            ai.complete_ollama_with_target(&a, &req, &base_v1)
                .unwrap()
                .text,
            "ollama-ok"
        );
        let _ = srv_handle.join();

        let paths = seen_paths.lock().unwrap();
        assert_eq!(paths.len(), 4, "{paths:?}");
        assert!(paths[0].starts_with("POST /v1/messages "), "{:?}", paths[0]);
        assert!(
            paths[1].starts_with("POST /v1beta/models/gemini-2.5-flash:generateContent "),
            "{:?}",
            paths[1]
        );
        assert!(paths[2].starts_with("GET /api/tags "), "{:?}", paths[2]);
        assert!(
            paths[3].starts_with("POST /v1/chat/completions "),
            "{:?}",
            paths[3]
        );

        assert_eq!(
            crate::router::cloud_probe_models_url("anthropic", "https://api.anthropic.com/v1/")
                .unwrap(),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            crate::router::cloud_probe_models_url(
                "gemini",
                "https://generativelanguage.googleapis.com/v1beta/"
            )
            .unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models?pageSize=50"
        );
    }

    #[test]
    fn parse_first_json_object_skips_leading_cli_warning_lines() {
        let noisy = "Warning: deprecated config flag\n[info] starting runtime\nNote: {not-json}\n{\"result\":\"ok\",\"is_error\":false}\ntrailing text";
        let val = parse_first_json_object(noisy).expect("should find JSON object after warnings");
        assert_eq!(val["result"].as_str(), Some("ok"));
        assert_eq!(val["is_error"].as_bool(), Some(false));

        let arr_noisy = "Warning: [cache] rebuilding index\n[{\"provider\":\"openai\"}]\n";
        let arr = parse_first_json_array(arr_noisy).expect("should find JSON array after banner");
        assert_eq!(arr[0]["provider"].as_str(), Some("openai"));
    }

    #[cfg(unix)]
    #[test]
    fn live_cli_complete_uses_cached_probe_and_dry_run_honors_flag() {
        use std::os::unix::fs::PermissionsExt;
        let _alone = cli_agents::login_caches_alone();
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-cache-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let count_file = dir.join("invocations.log");
        let stub = dir.join("claude");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nif [ \"$1\" = \"--version\" ]; then\n  echo \"claude 2.0.0\"\n  exit 0\nfi\nif [ \"$1\" = \"auth\" ]; then\n  echo '{{\"loggedIn\":true,\"authMethod\":\"oauth\"}}'\n  exit 0\nfi\nif [ \"$1\" = \"--help\" ]; then\n  echo \"--effort\"\n  exit 0\nfi\necho '{{\"result\":\"hello-live\",\"is_error\":false}}'\nexit 0\n",
            count_file.display()
        );
        fs::write(&stub, script).unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

        AgentLoginManager::invalidate_cache();
        let ai = AiRouter::with_claude_bin(stub.to_string_lossy().into_owned());

        // 1. dry_run=true && require_agent_login_even_in_dry_run=false spawns 0 subprocesses
        let dry = ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping".into(),
                provider: Some(ProviderKind::ClaudeCli),
                dry_run: true,
                require_agent_login_even_in_dry_run: false,
                ..Default::default()
            })
            .unwrap();
        assert!(dry.dry_run);
        assert!(!count_file.exists(), "dry_run must spawn 0 subprocesses");

        // 2. First live turn probes (version + auth only, skipping --help) + executes chat
        let live1 = ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi 1".into(),
                provider: Some(ProviderKind::ClaudeCli),
                dry_run: false,
                require_agent_login_even_in_dry_run: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(live1.text, "hello-live");
        let lines_after_first = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(
            lines_after_first,
            3,
            "expected version + auth + chat (no --help), got:\n{}",
            fs::read_to_string(&count_file).unwrap()
        );

        // 3. Second live turn within 30s TTL reuses cached preflight (only 1 chat subprocess)
        let live2 = ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi 2".into(),
                provider: Some(ProviderKind::ClaudeCli),
                dry_run: false,
                require_agent_login_even_in_dry_run: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(live2.text, "hello-live");
        let lines_after_second = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(
            lines_after_second, 4,
            "second live turn must reuse cached probe"
        );

        AgentLoginManager::invalidate_cache();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn has_any_ready_api_provider_detects_reachable_llama_cpp_and_vllm() {
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let srv_handle = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = srv.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let body = r#"{"object":"list","data":[{"id":"local-m"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });
        let mut llama_env = BTreeMap::new();
        llama_env.insert("LLAMA_CPP_BASE_URL".into(), format!("127.0.0.1:{port}"));
        let ai_llama = AiRouter::with_timeout(5)
            .with_test_loopback(true)
            .with_test_env(llama_env);
        assert!(ai_llama.has_any_ready_api_provider().unwrap());

        let mut vllm_env = BTreeMap::new();
        vllm_env.insert("VLLM_BASE_URL".into(), format!("127.0.0.1:{port}"));
        let ai_vllm = AiRouter::with_timeout(5)
            .with_test_loopback(true)
            .with_test_env(vllm_env);
        assert!(ai_vllm.has_any_ready_api_provider().unwrap());
        let _ = srv_handle.join();
    }

    #[cfg(unix)]
    #[test]
    fn complete_claude_cli_stops_flag_retries_when_deadline_expired() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-claude-deadline-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let count_file = dir.join("calls.log");
        let stub = dir.join("claude");
        // Exit with unknown option --safe-mode after ~0.75s while a grandchild holds stderr
        // open so run_cli_bounded finishes cleanly (~1.1s total) past the 1s deadline.
        let script = format!(
            "#!/bin/sh\necho call >> \"{}\"\necho \"error: unknown option '--safe-mode'\" >&2\n(sleep 5) &\nsleep 0.75\nexit 1\n",
            count_file.display()
        );
        fs::write(&stub, script).unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

        let ai = AiRouter::with_claude_bin(stub.to_string_lossy().into_owned());
        let err = ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::ClaudeCli),
                dry_run: false,
                timeout_secs: Some(1),
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            matches!(err, AiError::Timeout { .. }),
            "expected Timeout when deadline expired before flag retry, got {err}"
        );
        let calls = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(calls, 1, "must not spawn flag-fallback retry past deadline");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_winsock_10060_transport_maps_to_timeout() {
        #[derive(Debug)]
        struct WrapperError {
            source: std::io::Error,
        }
        impl std::fmt::Display for WrapperError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "opaque transport wrapper")
            }
        }
        impl std::error::Error for WrapperError {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.source)
            }
        }

        let winsock_msg = "http://127.0.0.1:62865/v1/chat/completions: Network Error: Error encountered in the status line: A connection attempt failed because the connected party did not properly respond after a period of time, or established connection failed because connected host has failed to respond. (os error 10060)".to_string();
        let plain_io = std::io::Error::other("transport failure");
        let err = classify_transport_err("openai", &plain_io, winsock_msg, None, Some(2));
        assert!(
            matches!(
                err,
                AiError::Timeout {
                    provider: "openai",
                    timeout_secs: 2
                }
            ),
            "expected Timeout for Winsock 10060, got {err:?}"
        );

        let wrapped = WrapperError {
            source: std::io::Error::new(std::io::ErrorKind::TimedOut, "socket read"),
        };
        let err_wrapped = classify_transport_err(
            "openai",
            &wrapped,
            "opaque transport wrapper".to_string(),
            None,
            Some(3),
        );
        assert!(
            matches!(
                err_wrapped,
                AiError::Timeout {
                    provider: "openai",
                    timeout_secs: 3
                }
            ),
            "expected Timeout for wrapped io::ErrorKind::TimedOut, got {err_wrapped:?}"
        );

        assert!(is_io_timeout(&std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "timed out"
        )));
        assert!(is_io_timeout(&std::io::Error::other(
            "socket failed (os error 10060)"
        )));
        assert!(!is_io_timeout(&std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "connection refused (os error 10061)"
        )));

        let err_http = classify_transport_err(
            "openai",
            &plain_io,
            "connection refused with key sk-test-secret-value".to_string(),
            Some("sk-test-secret-value"),
            Some(2),
        );
        match err_http {
            AiError::Http { provider, message } => {
                assert_eq!(provider, "openai");
                assert!(!message.contains("sk-test-secret-value"), "{message}");
            }
            other => panic!("expected Http error for non-timeout, got {other:?}"),
        }
    }
}
