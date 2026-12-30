//! Unified adapter registry, login & model discovery, and dual-role (`Chat` / `Coding`)
//! runners for local CLI agents:
//! - First-class: `agy`, `claude`, `codex`, `jeo`
//! - Extensible: `gemini`, `opencode`, `pi`
//!
//! Security invariants:
//! - Sanctioned official CLI subcommands only (zero token/cookie/keychain scraping).
//! - Direct `Command::new(bin).args(&argv)` spawns — never `sh -c`.
//! - Scrubbed child environments stripped of unrelated secrets & `jeo-bot` tokens.
//! - ANSI/C1/BiDi stripping + secret redaction on all captured output/errors.
//! - Strict input validation for model IDs, workspace paths, and leading-dash prompts.

use crate::{
    build_claude_args, build_claude_cli_env, build_claude_cli_stdin_prompt, emit_progress,
    is_retryable_cli_error_raw,
    orca_bridge::{OrcaAccountBridge, OrcaBridgeSnapshot, OrcaProviderAccounts, DEFAULT_ORCA_BIN},
    parse_first_json_object, probe_claude_cli_with_bin, run_cli_bounded,
    run_cli_bounded_with_context, AiError, AiRouter, ChatMessage, ChatRequest, ChatResponse,
    PrivatePromptFile, ProviderKind, DEFAULT_CLI_TIMEOUT_SECS, MAX_CLI_OUTPUT_BYTES,
    MAX_CLI_TIMEOUT_SECS,
};
use chrono::Utc;
use jeo_bot_policy::{
    build_bot_child_env, redact_secrets, strip_ansi_bidi_and_controls, validate_agent_model_id,
};
use jeo_bot_types::{
    AgentAuthStatus, AgentModelInfo, AgentRole, AgentSessionCapabilities, AuthSource, CliAgentKind,
    CodingExecutionPlan, LoginRouterSnapshot, ModelSource, TaskProgressSignal, ThinkingLevel,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const AGENT_PROBE_TIMEOUT_SECS: u64 = 4;
const LOGIN_CACHE_TTL: Duration = Duration::from_secs(30);

const STRIPPED_NON_AGENT_KEYS: &[&str] = &[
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
    "JEO_GEMINI_CREDS_PATH",
    "JEO_BOT_HOME",
    "JEO_BOTS_HOME",
    "JEO_BOT_TURN_SLUG",
    "JEO_SESSION_DIR",
    "JEO_WIKI_ROOT",
    "JEO_NO_MEMORY",
    "JEO_STATIC_MEMORY",
];

#[derive(Debug, Clone)]
pub struct AgentBinaryOverrides {
    pub bins: BTreeMap<CliAgentKind, String>,
    pub orca_bin: String,
}

impl Default for AgentBinaryOverrides {
    fn default() -> Self {
        Self {
            bins: BTreeMap::new(),
            orca_bin: DEFAULT_ORCA_BIN.to_string(),
        }
    }
}

impl AgentBinaryOverrides {
    /// Seal every known CLI agent binary (all 18 in `CliAgentKind::ALL`) plus `orca`
    /// to a nonexistent path so unit tests can never accidentally invoke real host CLIs (N8).
    pub fn all_missing(missing_bin: impl Into<String>) -> Self {
        let missing = missing_bin.into();
        let mut bins = BTreeMap::new();
        for kind in CliAgentKind::ALL {
            bins.insert(kind, missing.clone());
        }
        Self {
            bins,
            orca_bin: missing,
        }
    }

    pub fn with_bin(mut self, kind: CliAgentKind, bin: impl Into<String>) -> Self {
        self.bins.insert(kind, bin.into());
        self
    }

    pub fn with_orca_bin(mut self, bin: impl Into<String>) -> Self {
        self.orca_bin = bin.into();
        self
    }

    pub fn bin_for(&self, kind: CliAgentKind) -> &str {
        self.bins
            .get(&kind)
            .map(String::as_str)
            .unwrap_or_else(|| kind.as_str())
    }

    pub fn resolve_bin(&self, kind: CliAgentKind) -> String {
        resolve_cli_agent_binary(kind, self.bins.get(&kind).map(String::as_str))
    }

    pub fn orca_bridge(&self) -> OrcaAccountBridge {
        OrcaAccountBridge::new(self.orca_bin.clone())
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_exec_in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        for ext in ["", ".exe", ".cmd", ".bat"] {
            let candidate = dir.join(format!("{name}{ext}"));
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let candidate = dir.join(name);
        is_executable_file(&candidate).then_some(candidate)
    }
}

fn home_fallback_rel_dirs(kind: CliAgentKind) -> &'static [&'static str] {
    match kind {
        CliAgentKind::Agy => &[".gemini/bin", ".local/bin"],
        CliAgentKind::Claude => &[".local/bin", ".claude/local", ".bun/bin"],
        CliAgentKind::Codex => &[".local/bin", ".bun/bin"],
        CliAgentKind::Jeo => &[".bun/bin", ".local/bin"],
        CliAgentKind::Gemini => &[".gemini/bin", ".local/bin", ".bun/bin"],
        CliAgentKind::OpenCode => &[".opencode/bin", ".local/bin", ".bun/bin"],
        CliAgentKind::Pi => &[".local/bin", ".bun/bin"],
        _ => &[".local/bin", ".bun/bin"],
    }
}

/// Resolve a CLI agent binary with deterministic precedence:
/// 1. Explicit override (returned verbatim, never falls back).
/// 2. Absolute `PATH` entries.
/// 3. Agent-appropriate `$HOME` fallback dirs (only when `HOME` is absolute).
/// 4. Safe absolute system fallback dirs (e.g. `/opt/homebrew/bin`, `/usr/local/bin` on Unix).
pub fn find_cli_agent_binary_in(
    kind: CliAgentKind,
    override_bin: Option<&str>,
    path_env: Option<&std::ffi::OsStr>,
    home_dir: Option<&Path>,
    system_fallback_dirs: &[&Path],
) -> Option<PathBuf> {
    if let Some(raw) = override_bin {
        return Some(PathBuf::from(raw));
    }
    let name = kind.default_binary_name();
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            if let Some(found) = find_exec_in_dir(&dir, name) {
                return Some(found);
            }
        }
    }
    if let Some(home) = home_dir.filter(|h| h.is_absolute()) {
        for rel in home_fallback_rel_dirs(kind) {
            if let Some(found) = find_exec_in_dir(&home.join(rel), name) {
                return Some(found);
            }
        }
    }
    for sys_dir in system_fallback_dirs {
        if !sys_dir.is_absolute() {
            continue;
        }
        if let Some(found) = find_exec_in_dir(sys_dir, name) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn env_with_bin_dir_in_path(
    bin: &str,
    env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let bin_path = Path::new(bin);
    if !bin_path.is_absolute() {
        return env.clone();
    }
    let Some(parent) = bin_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && p.is_absolute())
    else {
        return env.clone();
    };
    let mut out = env.clone();
    let mut dirs: Vec<PathBuf> = out
        .get("PATH")
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    if dirs.iter().any(|d| d.as_path() == parent) {
        return out;
    }
    dirs.push(parent.to_path_buf());
    if let Ok(joined) = std::env::join_paths(&dirs) {
        out.insert("PATH".to_string(), joined.to_string_lossy().into_owned());
    }
    out
}

pub fn resolve_cli_agent_binary_in(
    kind: CliAgentKind,
    override_bin: Option<&str>,
    path_env: Option<&std::ffi::OsStr>,
    home_dir: Option<&Path>,
    system_fallback_dirs: &[&Path],
) -> String {
    find_cli_agent_binary_in(kind, override_bin, path_env, home_dir, system_fallback_dirs)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| kind.as_str().to_string())
}

pub fn resolve_cli_agent_binary(kind: CliAgentKind, override_bin: Option<&str>) -> String {
    let path_env = std::env::var_os("PATH");
    let home_os = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()));
    let home_path = home_os.as_deref().map(Path::new);
    #[cfg(unix)]
    let system_dirs: &[&Path] = &[Path::new("/opt/homebrew/bin"), Path::new("/usr/local/bin")];
    #[cfg(not(unix))]
    let system_dirs: &[&Path] = &[];
    resolve_cli_agent_binary_in(
        kind,
        override_bin,
        path_env.as_deref(),
        home_path,
        system_dirs,
    )
}

#[derive(Debug, Clone)]
pub struct CliCodingRequest {
    pub model: Option<String>,
    pub workspace: PathBuf,
    pub system_prompt: String,
    pub user_prompt: String,
    pub thinking: ThinkingLevel,
    pub timeout_secs: u64,
    pub claude_config_dir: Option<String>,
    pub profile_dir: Option<PathBuf>,
    pub messages: Option<Vec<ChatMessage>>,
    pub persistent_session: bool,
    pub resume_session_id: Option<String>,
    pub resume_rules_preamble: Option<String>,
    pub resume_recalled_context: Option<String>,
    /// M-5: Explicit bot/space/home context so Space `enforce` applies even when `JEO_BOT_TURN_SLUG` is unset.
    pub bot_slug: Option<String>,
    pub space_slug: Option<String>,
    pub jeo_bot_home: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CliCodingOutput {
    pub model: String,
    pub output: String,
    pub exit_code: i32,
    pub latency_ms: u64,
    pub native_session_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AgentProbeResult {
    pub installed: bool,
    pub version: Option<String>,
    pub cli_session_logged_in: bool,
    pub auth_source: AuthSource,
    pub auth_method: Option<String>,
    pub account_label: Option<String>,
    pub default_model: Option<String>,
    pub models: Vec<AgentModelInfo>,
    pub supports_chat: bool,
    pub supports_coding: bool,
    pub supports_model_discovery: bool,
    pub auth_note: Option<String>,
    pub capabilities_override: Option<AgentSessionCapabilities>,
}

pub trait CliAgentAdapter: Send + Sync {
    fn kind(&self) -> CliAgentKind;
    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)];
    fn default_model_hint(&self) -> &'static str;
    fn probe(&self, bin: &str, claude_config_dir: Option<&str>) -> AgentProbeResult {
        self.probe_with_profile(bin, claude_config_dir, None)
    }
    fn probe_with_profile(
        &self,
        bin: &str,
        claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult;
    fn login_argv(&self, device_auth: bool) -> Vec<String>;
    fn login_argv_for_profile(
        &self,
        device_auth: bool,
        _isolated: bool,
        _jeo_provider: Option<&str>,
    ) -> Vec<String> {
        self.login_argv(device_auth)
    }
    fn logout_argv(&self) -> Vec<String>;
    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError>;
    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        prompt: &str,
        thinking: ThinkingLevel,
        prompt_file: Option<&Path>,
        output_file: Option<&Path>,
    ) -> (Vec<String>, bool);
    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let _ = (req, model, out_file);
        None
    }
    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError>;
}

pub fn adapter_for(kind: CliAgentKind) -> Box<dyn CliAgentAdapter> {
    match kind {
        CliAgentKind::Agy => Box::new(AgyAdapter),
        CliAgentKind::Claude => Box::new(ClaudeAdapter),
        CliAgentKind::Codex => Box::new(CodexAdapter),
        CliAgentKind::Jeo => Box::new(JeoAdapter),
        CliAgentKind::Gemini => Box::new(GeminiAdapter),
        CliAgentKind::OpenCode => Box::new(OpenCodeAdapter),
        CliAgentKind::Pi => Box::new(PiAdapter),
        other => {
            if let Some(acp) = crate::acp_adapter::GenericAcpAdapter::new(other) {
                Box::new(acp)
            } else {
                Box::new(PiAdapter)
            }
        }
    }
}

pub fn build_cli_agent_env(
    agent: CliAgentKind,
    claude_config_dir: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    build_cli_agent_env_with_profile(agent, claude_config_dir, None)
}

pub fn build_cli_agent_env_with_profile(
    agent: CliAgentKind,
    claude_config_dir: Option<&str>,
    profile_dir: Option<&Path>,
) -> Result<BTreeMap<String, String>, String> {
    if let Some(dir) = profile_dir {
        let dir_s = dir.to_string_lossy();
        if dir_s.trim().is_empty() || dir_s.contains('\0') {
            return Err("managed profile_dir is empty or contains NUL byte".to_string());
        }
        if agent == CliAgentKind::Claude {
            return build_claude_cli_env(Some(dir_s.trim()));
        }
        let base: BTreeMap<String, String> = std::env::vars().collect();
        let mut filtered = build_cli_agent_env_from_base(agent, &base)?;
        let clean = dir_s.trim().to_string();
        let cfg_home = dir.join("config").to_string_lossy().to_string();
        let data_home = dir.join("data").to_string_lossy().to_string();
        let state_home = dir.join("state").to_string_lossy().to_string();
        match agent {
            CliAgentKind::Codex => {
                filtered.insert("CODEX_HOME".to_string(), clean);
            }
            CliAgentKind::OpenCode => {
                filtered.insert("HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Jeo => {
                filtered.insert("JEO_CONFIG_DIR".to_string(), clean.clone());
                filtered.insert("HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Agy => {
                filtered.insert("HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Gemini => {
                filtered.insert("HOME".to_string(), clean.clone());
                filtered.insert("GEMINI_CLI_HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Pi => {
                filtered.insert("HOME".to_string(), clean.clone());
                filtered.insert("PI_CODING_AGENT_DIR".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Kimi => {
                filtered.insert("HOME".to_string(), clean.clone());
                filtered.insert("KIMI_CODE_HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
            CliAgentKind::Claude => {}
            _ => {
                filtered.insert("HOME".to_string(), clean);
                filtered.insert("XDG_CONFIG_HOME".to_string(), cfg_home);
                filtered.insert("XDG_DATA_HOME".to_string(), data_home);
                filtered.insert("XDG_STATE_HOME".to_string(), state_home);
            }
        }
        return Ok(filtered);
    }
    if agent == CliAgentKind::Claude {
        return build_claude_cli_env(claude_config_dir);
    }
    let base: BTreeMap<String, String> = std::env::vars().collect();
    build_cli_agent_env_from_base(agent, &base)
}

pub fn build_cli_agent_env_from_base(
    agent: CliAgentKind,
    base: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut filtered = build_bot_child_env(base, &BTreeMap::new());
    filtered.retain(|k, _| {
        !STRIPPED_NON_AGENT_KEYS.contains(&k.as_str())
            && !k.starts_with("JEO_PROVIDER_")
            && (agent == CliAgentKind::Jeo || k != "JEO_CONFIG_DIR")
            && (agent == CliAgentKind::Codex || k != "CODEX_HOME")
            && (agent == CliAgentKind::Gemini || k != "GEMINI_CLI_HOME")
            && (agent == CliAgentKind::Pi || k != "PI_CODING_AGENT_DIR")
            && k != "CLAUDE_CONFIG_DIR"
    });
    if agent == CliAgentKind::Codex {
        if let Some(ch) = filtered.get("CODEX_HOME") {
            if ch.contains('\0') {
                return Err("CODEX_HOME contains NUL byte".to_string());
            }
        }
    }
    if agent == CliAgentKind::Kimi {
        if let Some(kh) = base.get("KIMI_CODE_HOME").filter(|v| !v.trim().is_empty()) {
            if kh.contains('\0') {
                return Err("KIMI_CODE_HOME contains NUL byte".to_string());
            }
            filtered.insert("KIMI_CODE_HOME".to_string(), kh.clone());
        }
    }
    Ok(filtered)
}

pub(crate) fn sanitize_output(raw: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(raw);
    redact_secrets(&stripped).text.trim().to_string()
}

fn sanitize_version(raw: &[u8]) -> Option<String> {
    String::from_utf8_lossy(raw)
        .lines()
        .map(sanitize_output)
        .find(|line| !line.is_empty())
        .map(|s| s.chars().take(120).collect())
}

fn safe_prompt_arg(prompt: &str) -> String {
    if prompt.starts_with('-') {
        format!("Prompt:\n{prompt}")
    } else {
        prompt.to_string()
    }
}

pub(crate) fn validate_optional_model(
    provider: &'static str,
    model: Option<&str>,
) -> Result<Option<String>, AiError> {
    let Some(raw) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    validate_agent_model_id(raw)
        .map(Some)
        .map_err(|e| AiError::Cli {
            provider,
            message: e.to_string(),
            retryable: false,
        })
}

fn build_catalog_models(
    agent: CliAgentKind,
    catalog: &[(&str, &str, bool)],
    logged_in: bool,
    default_model: Option<&str>,
) -> Vec<AgentModelInfo> {
    let locked_reason = if logged_in {
        None
    } else {
        Some(format!("Run `{}` to unlock", agent.login_hint()))
    };
    catalog
        .iter()
        .enumerate()
        .map(|(idx, (id, display, thinking))| AgentModelInfo {
            agent,
            id: (*id).to_string(),
            display_name: (*display).to_string(),
            source: ModelSource::Catalog,
            available: logged_in,
            is_default: default_model.map_or(idx == 0, |dm| dm == *id),
            roles: vec![AgentRole::Chat, AgentRole::Coding],
            supports_thinking: *thinking,
            locked_reason: locked_reason.clone(),
        })
        .collect()
}

pub(crate) struct ProbeTempDir(PathBuf);

impl ProbeTempDir {
    pub(crate) fn create() -> Option<Self> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("jeo-bot-probe-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        Some(Self(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ProbeTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn probe_version(
    provider: &'static str,
    bin: &str,
    env: &BTreeMap<String, String>,
) -> Result<Option<String>, AiError> {
    let args = vec!["--version".to_string()];
    let probe_dir = ProbeTempDir::create();
    let cwd = probe_dir.as_ref().map(ProbeTempDir::path);
    let out = run_cli_bounded(
        provider,
        bin,
        &args,
        env,
        cwd,
        None,
        AGENT_PROBE_TIMEOUT_SECS,
    )?;
    drop(probe_dir);
    if !out.status.success() {
        return Err(AiError::Cli {
            provider,
            message: "version probe exited non-zero".to_string(),
            retryable: false,
        });
    }
    Ok(sanitize_version(&out.stdout).or_else(|| sanitize_version(&out.stderr)))
}

pub(crate) fn compose_cli_prompt(system_prompt: &str, user_prompt: &str) -> String {
    if system_prompt.trim().is_empty() {
        user_prompt.to_string()
    } else {
        format!(
            "<system-instructions>\n{}\n</system-instructions>\n\n{}",
            system_prompt.trim(),
            user_prompt
        )
    }
}

fn extract_json_text_field(val: &Value) -> Option<String> {
    for key in ["response", "result", "text", "content", "message"] {
        if let Some(s) = val.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    if let Some(item) = val.get("item") {
        if item.get("type").and_then(Value::as_str) == Some("agent_message") {
            if let Some(s) = item.get("text").and_then(Value::as_str) {
                return Some(s.to_string());
            }
        }
    }
    None
}

pub fn parse_opencode_ndjson(raw: &str) -> Option<(String, Option<String>)> {
    let mut parts = Vec::new();
    let mut model = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if model.is_none() {
            model = val
                .get("model")
                .or_else(|| val.get("part").and_then(|p| p.get("model")))
                .and_then(Value::as_str)
                .map(sanitize_output)
                .filter(|s| !s.is_empty());
        }
        let ev_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "step_start" | "step_finish" | "session" | "tool_use" | "tool_call" | "tool_result"
            | "reasoning" => continue,
            "text" => {
                if let Some(txt) = val
                    .get("part")
                    .and_then(|p| p.get("text"))
                    .or_else(|| val.get("text"))
                    .or_else(|| val.get("content"))
                    .and_then(Value::as_str)
                {
                    if !txt.is_empty() {
                        parts.push(txt.to_string());
                    }
                }
            }
            "message" | "assistant" => {
                if let Some(txt) = extract_assistant_content_text(&val) {
                    if !txt.is_empty() {
                        parts.push(txt);
                    }
                }
            }
            _ => {
                if let Some(txt) = val
                    .get("response")
                    .or_else(|| val.get("result"))
                    .and_then(Value::as_str)
                {
                    if !txt.trim().is_empty() {
                        parts.push(txt.to_string());
                    }
                }
            }
        }
    }
    let joined = parts.join("");
    if joined.trim().is_empty() {
        None
    } else {
        Some((joined, model))
    }
}

pub fn parse_pi_ndjson(raw: &str) -> Option<(String, Option<String>)> {
    let mut final_msg = None;
    let mut deltas = Vec::new();
    let mut model = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if model.is_none() {
            model = val
                .get("model")
                .or_else(|| val.get("message").and_then(|m| m.get("model")))
                .and_then(Value::as_str)
                .map(sanitize_output)
                .filter(|s| !s.is_empty());
        }
        let ev_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "session"
            | "agent_start"
            | "agent_end"
            | "turn_start"
            | "turn_end"
            | "tool_execution_start"
            | "tool_execution_end" => continue,
            "message_end" | "message" | "assistant" => {
                let role = val
                    .get("message")
                    .and_then(|m| m.get("role"))
                    .or_else(|| val.get("role"))
                    .and_then(Value::as_str)
                    .unwrap_or("assistant");
                if role.eq_ignore_ascii_case("assistant") {
                    if let Some(txt) = extract_assistant_content_text(&val) {
                        if !txt.trim().is_empty() {
                            final_msg = Some(txt);
                        }
                    }
                }
            }
            "message_update" => {
                if let Some(ev) = val.get("assistantMessageEvent") {
                    let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
                    if kind == "text_delta" {
                        if let Some(d) = ev.get("delta").and_then(Value::as_str) {
                            deltas.push(d.to_string());
                        }
                    } else if kind == "text_end" {
                        if let Some(c) = ev.get("content").and_then(Value::as_str) {
                            if !c.trim().is_empty() {
                                final_msg = Some(c.to_string());
                            }
                        }
                    }
                }
            }
            _ => {
                if let Some(txt) = extract_json_text_field(&val) {
                    if !txt.trim().is_empty() && final_msg.is_none() {
                        final_msg = Some(txt);
                    }
                }
            }
        }
    }
    let text = final_msg.or_else(|| {
        let joined = deltas.join("");
        if joined.trim().is_empty() {
            None
        } else {
            Some(joined)
        }
    })?;
    Some((text, model))
}

fn extract_assistant_content_text(val: &Value) -> Option<String> {
    let target = val.get("message").unwrap_or(val);
    if let Some(s) = target.get("content").and_then(Value::as_str) {
        return Some(s.to_string());
    }
    if let Some(arr) = target.get("content").and_then(Value::as_array) {
        let mut out = Vec::new();
        for item in arr {
            if item.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    out.push(t);
                }
            }
        }
        if !out.is_empty() {
            return Some(out.join(""));
        }
    }
    extract_json_text_field(target)
}

fn unparsed_exit_zero_err(provider_label: &'static str) -> AiError {
    AiError::BadResponse {
        provider: provider_label,
        message: format!(
            "{provider_label} exited 0, but output could not be parsed (workspace may have been modified)"
        ),
    }
}

type NdjsonParser = fn(&str) -> Option<(String, Option<String>)>;

fn parse_ndjson_cli_output(
    provider_label: &'static str,
    provider_kind: ProviderKind,
    out: crate::CliOutput,
    fallback_model: &str,
    thinking: ThinkingLevel,
    is_coding: bool,
    parser: NdjsonParser,
) -> Result<ChatResponse, AiError> {
    if out.stdout_truncated || out.stderr_truncated {
        return Err(AiError::BadResponse {
            provider: provider_label,
            message: format!("CLI output exceeded {MAX_CLI_OUTPUT_BYTES} byte limit"),
        });
    }
    let stdout_s = String::from_utf8_lossy(&out.stdout);
    let stderr_s = String::from_utf8_lossy(&out.stderr);
    let trimmed = stdout_s.trim();
    if !out.status.success() {
        let err_raw = if !stderr_s.trim().is_empty() {
            stderr_s.trim()
        } else if !trimmed.is_empty() {
            trimmed
        } else {
            "CLI exited with non-zero status"
        };
        let retryable = if is_coding {
            false
        } else {
            out.status.code() == Some(2) || is_retryable_cli_error_raw(err_raw)
        };
        return Err(AiError::Cli {
            provider: provider_label,
            message: sanitize_output(err_raw),
            retryable,
        });
    }
    if let Some((text, model_opt)) = parser(trimmed) {
        return Ok(ChatResponse {
            provider: provider_kind,
            model: model_opt.unwrap_or_else(|| fallback_model.to_string()),
            text: sanitize_output(&text),
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(thinking),
            thinking_note: None,
            tool_calls: Vec::new(),
            stop_reason: None,
            account_rotation: None,
            usage: None,
            review_status: None,
            native_session_id: None,
            needs_confirm: false,
        });
    }
    if is_coding {
        return Err(unparsed_exit_zero_err(provider_label));
    }
    parse_generic_cli_chat_output(provider_label, provider_kind, out, fallback_model, thinking)
}

fn extract_codex_session_id(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            for key in ["thread_id", "session_id", "sessionId", "threadId"] {
                if let Some(s) = val
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Some(s.to_string());
                }
            }
            if let Some(s) = val
                .get("thread")
                .and_then(|t| t.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn extract_codex_output_text(stdout: &str, file_text: Option<&str>) -> Option<String> {
    if let Some(ft) = file_text.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(ft.to_string());
    }
    let mut last_agent_msg: Option<String> = None;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            let is_completed_agent_msg = val.get("type").and_then(Value::as_str)
                == Some("item.completed")
                && val
                    .get("item")
                    .and_then(|i| i.get("type"))
                    .and_then(Value::as_str)
                    == Some("agent_message");
            if is_completed_agent_msg {
                if let Some(txt) = val
                    .get("item")
                    .and_then(|i| i.get("text"))
                    .and_then(Value::as_str)
                {
                    if !txt.trim().is_empty() {
                        last_agent_msg = Some(txt.to_string());
                    }
                }
            } else if let Some(txt) = extract_json_text_field(&val) {
                last_agent_msg = Some(txt);
            }
        }
    }
    if last_agent_msg.is_some() {
        return last_agent_msg;
    }
    let trimmed = stdout.trim();
    if !trimmed.is_empty() && !trimmed.starts_with('{') {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn resolve_prompt_tmp_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("JEO_BOT_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("tmp");
    }
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(home).join(".jeo-bot").join("tmp");
    }
    std::env::temp_dir().join("jeo-bot-tmp")
}

struct PrivateOutputFile {
    path: PathBuf,
}

impl PrivateOutputFile {
    fn create(prefix: &str) -> Result<Self, AiError> {
        let dir = resolve_prompt_tmp_dir();
        fs::create_dir_all(&dir).map_err(|e| AiError::Cli {
            provider: "codex-cli",
            message: format!("failed to create private output dir: {e}"),
            retryable: false,
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        let mut rand_bytes = [0u8; 8];
        getrandom::getrandom(&mut rand_bytes).map_err(|e| AiError::Cli {
            provider: "codex-cli",
            message: format!("failed to generate temp output filename: {e}"),
            retryable: false,
        })?;
        let path = dir.join(format!(
            "{prefix}-{}-{}.txt",
            std::process::id(),
            jeo_bot_policy::hex_encode(&rand_bytes)
        ));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(&path).map_err(|e| AiError::Cli {
            provider: "codex-cli",
            message: format!("failed to create private output file: {e}"),
            retryable: false,
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn read_to_string(&self) -> Option<String> {
        let meta = fs::symlink_metadata(&self.path).ok()?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return None;
        }
        if meta.len() > MAX_CLI_OUTPUT_BYTES as u64 {
            return None;
        }
        fs::read_to_string(&self.path).ok()
    }
}

impl Drop for PrivateOutputFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn map_agy_effort(thinking: ThinkingLevel) -> Option<&'static str> {
    match thinking {
        ThinkingLevel::Auto => None,
        ThinkingLevel::Off => Some("none"),
        ThinkingLevel::Low => Some("low"),
        ThinkingLevel::Medium => Some("medium"),
        ThinkingLevel::High => Some("high"),
        ThinkingLevel::Max => Some("max"),
    }
}

fn agy_model_has_effort_suffix(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    const SUFFIXES: [&str; 6] = ["-none", "-low", "-medium", "-high", "-xhigh", "-max"];
    SUFFIXES.iter().any(|suffix| {
        lower
            .strip_suffix(suffix)
            .is_some_and(|prefix| !prefix.is_empty())
    })
}

fn map_agy_effort_for_model(model: Option<&str>, thinking: ThinkingLevel) -> Option<&'static str> {
    if model.is_some_and(agy_model_has_effort_suffix) {
        return None;
    }
    map_agy_effort(thinking)
}

fn map_codex_effort(thinking: ThinkingLevel) -> Option<&'static str> {
    match thinking {
        ThinkingLevel::Auto | ThinkingLevel::Off => None,
        ThinkingLevel::Low => Some("low"),
        ThinkingLevel::Medium => Some("medium"),
        ThinkingLevel::High | ThinkingLevel::Max => Some("high"),
    }
}

fn map_jeo_thinking(thinking: ThinkingLevel) -> Option<&'static str> {
    match thinking {
        ThinkingLevel::Auto | ThinkingLevel::Off => None,
        ThinkingLevel::Low => Some("low"),
        ThinkingLevel::Medium => Some("medium"),
        ThinkingLevel::High => Some("high"),
        ThinkingLevel::Max => Some("max"),
    }
}

fn map_claude_effort(thinking: ThinkingLevel) -> Option<&'static str> {
    match thinking {
        ThinkingLevel::Auto | ThinkingLevel::Off => None,
        ThinkingLevel::Low => Some("low"),
        ThinkingLevel::Medium => Some("medium"),
        ThinkingLevel::High => Some("high"),
        ThinkingLevel::Max => Some("max"),
    }
}

fn extract_signed_in_account(line: &str) -> Option<String> {
    // e.g. "Signed in as alice@example.test (Google OAuth)."
    let lower = line.to_ascii_lowercase();
    let idx = lower.find("signed in as ")?;
    let after = line[idx + "signed in as ".len()..].trim();
    let token = after
        .split([' ', '('])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(sanitize_output(token))
}

fn extract_auth_method_paren(line: &str) -> Option<String> {
    let start = line.find('(')?;
    let rest = &line[start + 1..];
    let end = rest.find(')')?;
    let method = rest[..end].trim();
    if method.is_empty() {
        None
    } else {
        Some(sanitize_output(method))
    }
}

pub fn parse_agy_models_output(raw: &str, logged_in: bool) -> Vec<AgentModelInfo> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for seg in raw.split(['\r', '\n']) {
        let clean = sanitize_output(seg);
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_ascii_lowercase();
        if lower.contains("fetching available models")
            || lower.starts_with("usage:")
            || lower.starts_with("available models")
            || lower.starts_with("error:")
        {
            continue;
        }
        let mut parts = clean.splitn(2, char::is_whitespace);
        let Some(id_raw) = parts.next().map(str::trim) else {
            continue;
        };
        if validate_agent_model_id(id_raw).is_err() {
            continue;
        }
        // Filter lone spinner symbols or plain single-word prose without digits/hyphens
        if !id_raw.contains('-')
            && !id_raw.contains('/')
            && !id_raw.bytes().any(|b| b.is_ascii_digit())
        {
            continue;
        }
        let display_name = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id_raw)
            .to_string();
        if !seen.insert(id_raw.to_string()) {
            continue;
        }
        out.push(AgentModelInfo {
            agent: CliAgentKind::Agy,
            id: id_raw.to_string(),
            display_name,
            source: ModelSource::Discovered,
            available: logged_in,
            is_default: out.is_empty(),
            roles: vec![AgentRole::Chat, AgentRole::Coding],
            supports_thinking: true,
            locked_reason: if logged_in {
                None
            } else {
                Some("Run `agy login` to unlock".to_string())
            },
        });
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JeoParsedStatus {
    pub version: Option<String>,
    pub logged_in: bool,
    pub default_model: Option<String>,
    pub ready_providers: Vec<String>,
    pub auth_kind: Option<String>,
}

pub fn parse_jeo_status_json(raw: &str) -> Option<JeoParsedStatus> {
    let val = parse_first_json_object(raw.trim())?;
    let version = val
        .get("version")
        .and_then(Value::as_str)
        .map(sanitize_output)
        .filter(|s| !s.is_empty());
    let default_model = val
        .get("defaultModel")
        .and_then(Value::as_str)
        .map(sanitize_output)
        .filter(|s| !s.is_empty());
    let mut ready_providers = Vec::new();
    let mut first_auth_kind = None;
    let mut logged_in = false;
    if let Some(arr) = val.get("providers").and_then(Value::as_array) {
        for p in arr {
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let ready = p.get("ready").and_then(Value::as_bool).unwrap_or(false);
            let auth_kind = p
                .get("authKind")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let explicit_logged = p.get("loggedIn").and_then(Value::as_bool).unwrap_or(false);
            let is_authed = explicit_logged
                || (ready && matches!(auth_kind.as_str(), "oauth" | "api_key" | "cli_session"));
            if is_authed {
                logged_in = true;
                if first_auth_kind.is_none() && !auth_kind.is_empty() && auth_kind != "none" {
                    first_auth_kind = Some(auth_kind);
                }
                if !name.is_empty() {
                    ready_providers.push(sanitize_output(name));
                }
            }
        }
    }
    Some(JeoParsedStatus {
        version,
        logged_in,
        default_model,
        ready_providers,
        auth_kind: first_auth_kind,
    })
}

pub fn parse_jeo_auth_status_text(
    raw: &str,
) -> (bool, Option<String>, Vec<String>, Option<String>) {
    let mut logged_in = false;
    let mut default_model = None;
    let mut ready_providers = Vec::new();
    let mut account_label = None;
    for line in raw.lines() {
        let clean = sanitize_output(line);
        if clean.is_empty() {
            continue;
        }
        if let Some(rest) = clean.strip_prefix("Default model:") {
            let m = rest.trim();
            if !m.is_empty() && validate_agent_model_id(m).is_ok() {
                default_model = Some(m.to_string());
            }
            continue;
        }
        let lower = clean.to_ascii_lowercase();
        if lower.starts_with("provider")
            || lower.starts_with("===")
            || lower.starts_with("ollama base")
            || lower.starts_with("openai base")
        {
            continue;
        }
        let tokens: Vec<String> = lower
            .split_whitespace()
            .map(|t| {
                t.trim_matches(|c: char| matches!(c, ':' | ',' | ';' | '(' | ')'))
                    .to_string()
            })
            .collect();
        let has_set_status = tokens
            .iter()
            .enumerate()
            .any(|(idx, tok)| tok == "set" && !(idx > 0 && tokens[idx - 1] == "not"));
        if has_set_status {
            let mut parts = clean.split_whitespace();
            if let Some(prov) = parts.next() {
                if !prov.is_empty() {
                    logged_in = true;
                    ready_providers.push(prov.to_string());
                }
            }
            if account_label.is_none() {
                if let (Some(lt), Some(gt)) = (clean.find('<'), clean.find('>')) {
                    if gt > lt + 1 {
                        account_label = Some(clean[lt + 1..gt].trim().to_string());
                    }
                }
            }
        }
    }
    (logged_in, default_model, ready_providers, account_label)
}

pub fn parse_jeo_provider_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let clean = sanitize_output(line);
        let lower = clean.to_ascii_lowercase();
        if clean.is_empty()
            || lower.contains("no custom providers")
            || lower.starts_with("add one:")
            || lower.starts_with("or use a preset:")
            || lower.starts_with("search providers")
        {
            continue;
        }
        if lower.contains("[ready]") {
            if let Some(name) = clean.split_whitespace().next() {
                out.push(name.to_string());
            }
        }
    }
    out
}

pub struct AgyAdapter;

const AGY_CATALOG: &[(&str, &str, bool)] = &[
    ("gemini-4-neon-high", "Gemini Neon (High)", true),
    ("gemini-4-carbon-high", "Gemini Carbon (High)", true),
    ("gemini-helium-high", "Gemini Helium (High)", true),
    ("gemini-4-hydrogen-high", "Gemini Hydrogen (High)", true),
];

impl CliAgentAdapter for AgyAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Agy
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        AGY_CATALOG
    }

    fn default_model_hint(&self) -> &'static str {
        "gemini-4-neon-high"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::Agy, None, profile_dir) else {
            return unavailable_probe(true, true, true);
        };
        let Ok(version) = probe_version("agy-cli", bin, &env) else {
            return unavailable_probe(true, true, true);
        };
        let status_args = vec!["login".to_string(), "--status".to_string()];
        let (logged_in, auth_method, account_label) = match run_cli_bounded(
            "agy-cli",
            bin,
            &status_args,
            &env,
            None,
            None,
            AGENT_PROBE_TIMEOUT_SECS,
        ) {
            Ok(out) => {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let clean = sanitize_output(&text);
                let is_ok =
                    out.status.success() && !clean.to_ascii_lowercase().contains("not signed in");
                (
                    is_ok,
                    extract_auth_method_paren(&clean),
                    if is_ok {
                        extract_signed_in_account(&clean)
                    } else {
                        None
                    },
                )
            }
            Err(_) => (false, None, None),
        };

        let mut models = Vec::new();
        if logged_in {
            let model_args = vec!["models".to_string()];
            if let Ok(out) = run_cli_bounded(
                "agy-cli",
                bin,
                &model_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if out.status.success() && !out.stdout_truncated {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    models = parse_agy_models_output(&raw, true);
                }
            }
        }
        if models.is_empty() {
            models = build_catalog_models(CliAgentKind::Agy, AGY_CATALOG, logged_in, None);
        }
        let default_model = models.first().map(|m| m.id.clone());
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
            account_label,
            default_model,
            models,
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: true,
            auth_note: None,
            capabilities_override: None,
        }
    }

    fn login_argv(&self, device_auth: bool) -> Vec<String> {
        if device_auth {
            vec!["login".to_string(), "--no-browser".to_string()]
        } else {
            vec!["login".to_string()]
        }
    }

    fn logout_argv(&self) -> Vec<String> {
        vec!["logout".to_string()]
    }

    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        // `agy 1.6.4` parses `-p` as taking the immediately following argv token as its
        // prompt, so pass all options first and finish with `-p=<prompt>`.
        let mut args = vec![
            "--output-format".to_string(),
            "json".to_string(),
            "--mode".to_string(),
            "plan".to_string(),
            "--sandbox".to_string(),
            "--disable-slash-commands".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        if let Some(eff) = map_agy_effort_for_model(model, requested_thinking) {
            args.push("--effort".to_string());
            args.push(eff.to_string());
        }
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &build_claude_cli_stdin_prompt(req),
        );
        args.push(format!("-p={prompt}"));
        Some(args)
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let model = validate_optional_model("agy-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Agy, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                provider: "agy-cli",
                message: msg,
                retryable: false,
            })?;
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let args = self
            .build_chat_argv(req, model.as_deref(), None)
            .ok_or_else(|| AiError::Cli {
                provider: "agy-cli",
                message: "failed to construct agy chat argv".to_string(),
                retryable: false,
            })?;
        let cwd = req
            .workspace
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_dir());
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!(
                    "calling agy-cli ({})",
                    model.as_deref().unwrap_or("default")
                ),
            },
        );
        let out = run_cli_bounded_with_context(
            "agy-cli",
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
        parse_generic_cli_chat_output(
            "agy-cli",
            ProviderKind::AgyCli,
            out,
            model.as_deref().unwrap_or("agy-default"),
            requested_thinking,
        )
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        prompt: &str,
        thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "--output-format".to_string(),
            "json".to_string(),
            "--mode".to_string(),
            "accept-edits".to_string(),
            "--add-dir".to_string(),
            workspace.to_string_lossy().to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        if let Some(eff) = map_agy_effort_for_model(model, thinking) {
            args.push("--effort".to_string());
            args.push(eff.to_string());
        }
        args.push(format!("-p={prompt}"));
        (args, false)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("agy-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Agy, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                provider: "agy-cli",
                message: msg,
                retryable: false,
            })?;
        let full_prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt),
        );
        let (args, _) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            &full_prompt,
            req.thinking,
            None,
            None,
        );
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "agy-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            None,
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let resp = parse_generic_cli_coding_output(
            "agy-cli",
            ProviderKind::AgyCli,
            out,
            model.as_deref().unwrap_or("agy-default"),
            req.thinking,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id: None,
        })
    }
}

pub struct ClaudeAdapter;

const CLAUDE_CATALOG: &[(&str, &str, bool)] = &[
    ("sonnet", "Claude Sonnet (alias)", true),
    ("opus", "Claude Opus (alias)", true),
    ("haiku", "Claude Haiku (alias)", false),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6", true),
    ("claude-opus-4-6", "Claude Opus 4.6", true),
    ("claude-haiku-4-5", "Claude Haiku 4.5", false),
];

impl CliAgentAdapter for ClaudeAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Claude
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        CLAUDE_CATALOG
    }

    fn default_model_hint(&self) -> &'static str {
        "sonnet"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let effective_cfg = profile_dir
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| claude_config_dir.map(str::to_string));
        let st = probe_claude_cli_with_bin(bin, effective_cfg.as_deref());
        // S-H3: Never spawn `claude models` (which can spend inference quota or trigger /login);
        // discover only non-spending local settings.json model + static catalog.
        let mut models =
            build_catalog_models(CliAgentKind::Claude, CLAUDE_CATALOG, st.logged_in, None);
        let mut has_discovered = false;
        if let Some(cfg_model) = discover_claude_local_model(effective_cfg.as_deref()) {
            has_discovered = true;
            if !models.iter().any(|m| m.id == cfg_model) {
                models.insert(
                    0,
                    AgentModelInfo {
                        agent: CliAgentKind::Claude,
                        id: cfg_model.clone(),
                        display_name: cfg_model,
                        source: ModelSource::Discovered,
                        available: st.logged_in,
                        is_default: true,
                        roles: vec![AgentRole::Chat, AgentRole::Coding],
                        supports_thinking: true,
                        locked_reason: if st.logged_in {
                            None
                        } else {
                            Some(format!(
                                "Run `{}` to unlock",
                                CliAgentKind::Claude.login_hint()
                            ))
                        },
                    },
                );
                for m in models.iter_mut().skip(1) {
                    m.is_default = false;
                }
            }
        }
        let default_model = models.first().map(|m| m.id.clone());
        AgentProbeResult {
            installed: st.available,
            version: st.version,
            cli_session_logged_in: st.logged_in,
            auth_source: if st.logged_in {
                AuthSource::CliSession
            } else {
                AuthSource::None
            },
            auth_method: st.auth_method,
            account_label: None,
            default_model,
            models,
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: has_discovered,
            auth_note: None,
            capabilities_override: None,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        vec!["auth".to_string(), "login".to_string()]
    }

    fn logout_argv(&self) -> Vec<String> {
        vec!["auth".to_string(), "logout".to_string()]
    }

    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let effort = match requested_thinking {
            ThinkingLevel::Auto | ThinkingLevel::Off => None,
            other => Some(other.as_str()),
        };
        Some(build_claude_args(
            false,
            true,
            false,
            None,
            &req.system_prompt,
            model,
            effort,
            req.persistent_session,
            req.resume_session_id.as_deref(),
        ))
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let mut r = req.clone();
        r.provider = Some(ProviderKind::ClaudeCli);
        AiRouter::with_claude_bin(bin).complete(&r)
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        _prompt: &str,
        thinking: ThinkingLevel,
        prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "-p".to_string(),
            "--no-session-persistence".to_string(),
            "--permission-mode".to_string(),
            "acceptEdits".to_string(),
            "--permission-prompts".to_string(),
            "none".to_string(),
            "--add-dir".to_string(),
            workspace.to_string_lossy().to_string(),
            "--output-format".to_string(),
            "json".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push(format!("--model={m}"));
        }
        if let Some(eff) = map_claude_effort(thinking) {
            args.push("--effort".to_string());
            args.push(eff.to_string());
        }
        if let Some(pf) = prompt_file {
            args.push("--system-prompt-file".to_string());
            args.push(pf.to_string_lossy().to_string());
        }
        (args, true)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("claude-cli", req.model.as_deref())?;
        let effective_cfg = req
            .profile_dir
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| req.claude_config_dir.clone());
        let env = build_claude_cli_env(effective_cfg.as_deref()).map_err(|msg| AiError::Cli {
            provider: "claude-cli",
            message: msg,
            retryable: false,
        })?;
        let merged_system =
            crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref());
        let base_stdin_prompt =
            crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt);
        let stdin_prompt = if req.persistent_session
            && req
                .resume_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            crate::prepend_resume_user_context(
                req.resume_rules_preamble.as_deref(),
                req.resume_recalled_context.as_deref(),
                &base_stdin_prompt,
            )
        } else {
            base_stdin_prompt
        };
        let prompt_guard = if !merged_system.trim().is_empty() {
            Some(PrivatePromptFile::create(&merged_system)?)
        } else {
            None
        };
        let pf = prompt_guard.as_ref().map(PrivatePromptFile::path);
        let timeout_secs = req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS);
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let start = Instant::now();

        let mut use_perm_prompts = true;
        let mut use_effort = map_claude_effort(req.thinking).is_some();
        let mut use_prompt_file = pf.is_some();

        let build_args = |perm_prompts: bool, effort: bool, prompt_file: bool| {
            let mut args = vec!["-p".to_string()];
            if !req.persistent_session {
                args.push("--no-session-persistence".to_string());
            } else if let Some(sid) = req
                .resume_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                args.push("--resume".to_string());
                args.push(sid.to_string());
            }
            args.push("--permission-mode".to_string());
            args.push("acceptEdits".to_string());
            if perm_prompts {
                args.push("--permission-prompts".to_string());
                args.push("none".to_string());
            }
            args.extend([
                "--add-dir".to_string(),
                req.workspace.to_string_lossy().to_string(),
                "--output-format".to_string(),
                "json".to_string(),
            ]);
            if let Some(ref m) = model {
                args.push(format!("--model={m}"));
            }
            if effort {
                if let Some(eff) = map_claude_effort(req.thinking) {
                    args.push("--effort".to_string());
                    args.push(eff.to_string());
                }
            }
            if !merged_system.trim().is_empty() {
                if prompt_file {
                    if let Some(path) = pf {
                        args.push("--system-prompt-file".to_string());
                        args.push(path.to_string_lossy().to_string());
                    }
                } else {
                    args.push(format!("--system-prompt={merged_system}"));
                }
            }
            args
        };

        let mut out = run_cli_bounded_with_context(
            "claude-cli",
            bin,
            &build_args(use_perm_prompts, use_effort, use_prompt_file),
            &env,
            Some(&req.workspace),
            Some(stdin_prompt.as_bytes()),
            timeout_secs,
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;

        for _ in 0..3 {
            if out.status.success() {
                break;
            }
            let stderr_lower = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
            let mut changed = false;
            if use_perm_prompts
                && stderr_lower.contains("--permission-prompts")
                && (stderr_lower.contains("unknown option")
                    || stderr_lower.contains("unrecognized"))
            {
                use_perm_prompts = false;
                changed = true;
            } else if use_effort
                && stderr_lower.contains("--effort")
                && (stderr_lower.contains("unknown option")
                    || stderr_lower.contains("unrecognized"))
            {
                use_effort = false;
                changed = true;
            } else if use_prompt_file
                && stderr_lower.contains("--system-prompt-file")
                && (stderr_lower.contains("unknown option")
                    || stderr_lower.contains("unrecognized"))
                && merged_system.len() <= 32 * 1024
            {
                use_prompt_file = false;
                changed = true;
            }
            if !changed {
                break;
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs()
                .max(1);
            out = run_cli_bounded_with_context(
                "claude-cli",
                bin,
                &build_args(use_perm_prompts, use_effort, use_prompt_file),
                &env,
                Some(&req.workspace),
                Some(stdin_prompt.as_bytes()),
                remaining,
                req.bot_slug.as_deref(),
                req.space_slug.as_deref(),
                req.jeo_bot_home.as_deref(),
            )?;
        }
        drop(prompt_guard);
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let raw_stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let native_session_id = crate::parse_first_json_object(raw_stdout.trim()).and_then(|v| {
            v.get("session_id")
                .or_else(|| v.get("sessionId"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
        let resp = parse_generic_cli_coding_output(
            "claude-cli",
            ProviderKind::ClaudeCli,
            out,
            model.as_deref().unwrap_or("claude-cli-default"),
            req.thinking,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id,
        })
    }
}

pub struct CodexAdapter;

const CODEX_CATALOG: &[(&str, &str, bool)] = &[
    ("gpt-5.4", "GPT-5.4", true),
    ("gpt-5.3-codex", "GPT-5.3 Codex", true),
    ("gpt-5-codex", "GPT-5 Codex", true),
    ("o4-mini", "o4-mini", true),
    ("o3", "o3", true),
];

impl CliAgentAdapter for CodexAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Codex
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        CODEX_CATALOG
    }

    fn default_model_hint(&self) -> &'static str {
        "gpt-5.3-codex"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::Codex, None, profile_dir)
        else {
            return unavailable_probe(true, true, false);
        };
        let Ok(version) = probe_version("codex-cli", bin, &env) else {
            return unavailable_probe(true, true, false);
        };
        let args = vec!["login".to_string(), "status".to_string()];
        let (logged_in, auth_method) = match run_cli_bounded(
            "codex-cli",
            bin,
            &args,
            &env,
            None,
            None,
            AGENT_PROBE_TIMEOUT_SECS,
        ) {
            Ok(out) => {
                let text = sanitize_output(&format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ));
                let lower = text.to_ascii_lowercase();
                let is_ok = out.status.success()
                    && lower.contains("logged in")
                    && !lower.contains("not logged in");
                let method = if lower.contains("chatgpt") {
                    Some("chatgpt".to_string())
                } else if lower.contains("api key") {
                    Some("api_key".to_string())
                } else if is_ok {
                    Some("cli_session".to_string())
                } else {
                    None
                };
                (is_ok, method)
            }
            Err(_) => (false, None),
        };
        // S-H3: Never spawn `codex models` (which can spend inference quota or trigger prompt path);
        // discover only non-spending local config.toml model + static catalog.
        let mut models = build_catalog_models(CliAgentKind::Codex, CODEX_CATALOG, logged_in, None);
        let mut has_discovered = false;
        let codex_home = profile_dir
            .map(PathBuf::from)
            .or_else(|| env.get("CODEX_HOME").map(PathBuf::from));
        if let Some(cfg_model) = discover_codex_local_model(codex_home.as_deref()) {
            has_discovered = true;
            if !models.iter().any(|m| m.id == cfg_model) {
                models.insert(
                    0,
                    AgentModelInfo {
                        agent: CliAgentKind::Codex,
                        id: cfg_model.clone(),
                        display_name: cfg_model,
                        source: ModelSource::Discovered,
                        available: logged_in,
                        is_default: true,
                        roles: vec![AgentRole::Chat, AgentRole::Coding],
                        supports_thinking: true,
                        locked_reason: if logged_in {
                            None
                        } else {
                            Some(format!(
                                "Run `{}` to unlock",
                                CliAgentKind::Codex.login_hint()
                            ))
                        },
                    },
                );
                for m in models.iter_mut().skip(1) {
                    m.is_default = false;
                }
            }
        }
        let default_model = models.first().map(|m| m.id.clone());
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
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: has_discovered,
            auth_note: None,
            capabilities_override: None,
        }
    }

    fn login_argv(&self, device_auth: bool) -> Vec<String> {
        if device_auth {
            vec!["login".to_string(), "--device-auth".to_string()]
        } else {
            vec!["login".to_string()]
        }
    }

    fn logout_argv(&self) -> Vec<String> {
        vec!["logout".to_string()]
    }

    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        // R2-H1 + R2-M1: codex-cli requires exec-level options (--sandbox, --color)
        // BEFORE the `resume` subcommand; keep --sandbox read-only on resumed chat turns too.
        let mut args = vec![
            "exec".to_string(),
            "--sandbox".to_string(),
            "read-only".to_string(),
            "--color".to_string(),
            "never".to_string(),
        ];
        let resume_id = if req.persistent_session {
            req.resume_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        if let Some(tid) = resume_id {
            args.push("resume".to_string());
            args.push(tid.to_string());
        } else if !req.persistent_session {
            args.push("--ephemeral".to_string());
        }
        args.extend(["--skip-git-repo-check".to_string(), "--json".to_string()]);
        if let Some(path) = out_file {
            args.push("-o".to_string());
            args.push(path.to_string_lossy().to_string());
        }
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        if let Some(eff) = map_codex_effort(requested_thinking) {
            args.push("-c".to_string());
            args.push(format!("model_reasoning_effort=\"{eff}\""));
        }
        args.push("-".to_string());
        Some(args)
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let model = validate_optional_model("codex-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Codex, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                    provider: "codex-cli",
                    message: msg,
                    retryable: false,
                })?;
        let out_file = PrivateOutputFile::create("codex-last")?;
        let args = self
            .build_chat_argv(req, model.as_deref(), Some(out_file.path()))
            .ok_or_else(|| AiError::Cli {
                provider: "codex-cli",
                message: "failed to construct codex chat argv".to_string(),
                retryable: false,
            })?;
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let merged_system =
            crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref());
        let base_user_prompt = build_claude_cli_stdin_prompt(req);
        // R3-M2 + R3-M3: Codex chat already includes assembled.system_prompt (including recall)
        // in merged_system, so only prepend attached-ID rules/summary here (never duplicate recall).
        let user_prompt = if req.persistent_session
            && req
                .resume_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            crate::prepend_resume_user_context(
                req.resume_rules_preamble.as_deref(),
                None,
                &base_user_prompt,
            )
        } else {
            base_user_prompt
        };
        let stdin_prompt = compose_cli_prompt(&merged_system, &user_prompt);
        let cwd = req
            .workspace
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_dir());
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!(
                    "calling codex-cli ({})",
                    model.as_deref().unwrap_or("default")
                ),
            },
        );
        let out = run_cli_bounded_with_context(
            "codex-cli",
            bin,
            &args,
            &env,
            cwd,
            Some(stdin_prompt.as_bytes()),
            timeout_secs,
            (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
            None,
            None,
        )?;
        let file_text = out_file.read_to_string();
        drop(out_file);
        if out.stdout_truncated || out.stderr_truncated {
            return Err(AiError::BadResponse {
                provider: "codex-cli",
                message: format!("CLI output exceeded {MAX_CLI_OUTPUT_BYTES} byte limit"),
            });
        }
        let stdout_s = String::from_utf8_lossy(&out.stdout);
        let stderr_s = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            let err_raw = if !stderr_s.trim().is_empty() {
                stderr_s.trim()
            } else {
                stdout_s.trim()
            };
            let retryable = is_retryable_cli_error_raw(err_raw);
            return Err(AiError::Cli {
                provider: "codex-cli",
                message: sanitize_output(err_raw),
                retryable,
            });
        }
        let native_session_id = extract_codex_session_id(&stdout_s);
        let text = extract_codex_output_text(&stdout_s, file_text.as_deref())
            .map(|t| sanitize_output(&t))
            .ok_or_else(|| AiError::BadResponse {
                provider: "codex-cli",
                message: "codex exec produced no assistant message".to_string(),
            })?;
        Ok(ChatResponse {
            provider: ProviderKind::CodexCli,
            model: model.unwrap_or_else(|| "codex-default".to_string()),
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(requested_thinking),
            thinking_note: None,
            tool_calls: Vec::new(),
            stop_reason: None,
            account_rotation: None,
            usage: None,
            review_status: None,
            native_session_id,
            needs_confirm: false,
        })
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        _prompt: &str,
        thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "exec".to_string(),
            "--sandbox".to_string(),
            "workspace-write".to_string(),
            "--ephemeral".to_string(),
            "--skip-git-repo-check".to_string(),
            "--color".to_string(),
            "never".to_string(),
            "--json".to_string(),
            "-C".to_string(),
            workspace.to_string_lossy().to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        if let Some(eff) = map_codex_effort(thinking) {
            args.push("-c".to_string());
            args.push(format!("model_reasoning_effort=\"{eff}\""));
        }
        if let Some(of) = output_file {
            args.push("-o".to_string());
            args.push(of.to_string_lossy().to_string());
        }
        args.push("-".to_string());
        (args, true)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("codex-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Codex, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                    provider: "codex-cli",
                    message: msg,
                    retryable: false,
                })?;
        let out_file = PrivateOutputFile::create("codex-code-last")?;
        let mut args = if req.persistent_session {
            if let Some(tid) = req
                .resume_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                // R2-H1 + R2-M1: exec-level flags (--sandbox, --color, -C) MUST precede `resume`.
                let mut a = vec![
                    "exec".to_string(),
                    "--sandbox".to_string(),
                    "workspace-write".to_string(),
                    "--color".to_string(),
                    "never".to_string(),
                    "-C".to_string(),
                    req.workspace.to_string_lossy().to_string(),
                    "resume".to_string(),
                    tid.to_string(),
                    "--skip-git-repo-check".to_string(),
                    "--json".to_string(),
                ];
                if let Some(m) = model.as_deref().filter(|s| !s.trim().is_empty()) {
                    a.push("-m".to_string());
                    a.push(m.to_string());
                }
                if let Some(eff) = map_codex_effort(req.thinking) {
                    a.push("-c".to_string());
                    a.push(format!("model_reasoning_effort=\"{eff}\""));
                }
                a.push("-o".to_string());
                a.push(out_file.path().to_string_lossy().to_string());
                a.push("-".to_string());
                a
            } else {
                let (mut a, _) = self.build_coding_argv(
                    model.as_deref(),
                    &req.workspace,
                    &req.user_prompt,
                    req.thinking,
                    None,
                    Some(out_file.path()),
                );
                a.retain(|x| x != "--ephemeral");
                a
            }
        } else {
            self.build_coding_argv(
                model.as_deref(),
                &req.workspace,
                &req.user_prompt,
                req.thinking,
                None,
                Some(out_file.path()),
            )
            .0
        };
        let _ = &mut args;
        let merged_system =
            crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref());
        let base_rendered_user =
            crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt);
        // R3-M2 + R3-M3: Codex coding only carries soul in system_prompt, so prepend both
        // attached-ID rules/summary and recalled context to the user section on resumed turns.
        let rendered_user = if req.persistent_session
            && req
                .resume_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            crate::prepend_resume_user_context(
                req.resume_rules_preamble.as_deref(),
                req.resume_recalled_context.as_deref(),
                &base_rendered_user,
            )
        } else {
            base_rendered_user
        };
        let stdin_prompt = compose_cli_prompt(&merged_system, &rendered_user);
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "codex-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            Some(stdin_prompt.as_bytes()),
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let file_text = out_file.read_to_string();
        drop(out_file);
        let code = out.status.code().unwrap_or(1);
        let stdout_s = String::from_utf8_lossy(&out.stdout);
        let stderr_s = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            let err_raw = if !stderr_s.trim().is_empty() {
                stderr_s.trim()
            } else {
                stdout_s.trim()
            };
            return Err(AiError::Cli {
                provider: "codex-cli",
                message: sanitize_output(err_raw),
                retryable: false,
            });
        }
        let native_session_id = extract_codex_session_id(&stdout_s);
        let text = extract_codex_output_text(&stdout_s, file_text.as_deref())
            .map(|t| sanitize_output(&t))
            .ok_or_else(|| unparsed_exit_zero_err("codex-cli"))?;
        Ok(CliCodingOutput {
            model: model.unwrap_or_else(|| "codex-default".to_string()),
            output: text,
            exit_code: code,
            latency_ms,
            native_session_id,
        })
    }
}

pub struct JeoAdapter;

const JEO_CATALOG: &[(&str, &str, bool)] = &[
    (
        "antigravity/gemini-helium-tiered-xhigh",
        "Jeo Antigravity Helium",
        true,
    ),
    ("openai/gpt-5.4", "Jeo OpenAI GPT-5.4", true),
    (
        "anthropic/claude-sonnet-4-6",
        "Jeo Anthropic Sonnet 4.6",
        true,
    ),
];

impl CliAgentAdapter for JeoAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Jeo
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        JEO_CATALOG
    }

    fn default_model_hint(&self) -> &'static str {
        "antigravity/gemini-helium-tiered-xhigh"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::Jeo, None, profile_dir) else {
            return unavailable_probe(true, true, true);
        };
        let Ok(mut version) = probe_version("jeo-cli", bin, &env) else {
            return unavailable_probe(true, true, true);
        };
        let mut logged_in = false;
        let mut default_model: Option<String> = None;
        let mut ready_providers: Vec<String> = Vec::new();
        let mut auth_method: Option<String> = None;
        let mut account_label: Option<String> = None;

        let status_args = vec!["status".to_string(), "--json".to_string()];
        if let Ok(out) = run_cli_bounded(
            "jeo-cli",
            bin,
            &status_args,
            &env,
            None,
            None,
            AGENT_PROBE_TIMEOUT_SECS,
        ) {
            if out.status.success() && !out.stdout_truncated {
                let raw = String::from_utf8_lossy(&out.stdout);
                if let Some(parsed) = parse_jeo_status_json(&raw) {
                    if version.is_none() {
                        version = parsed.version;
                    }
                    logged_in = parsed.logged_in;
                    default_model = parsed.default_model;
                    ready_providers = parsed.ready_providers;
                    auth_method = parsed.auth_kind;
                }
            }
        }
        if !logged_in && default_model.is_none() {
            let auth_args = vec!["auth".to_string(), "status".to_string()];
            if let Ok(out) = run_cli_bounded(
                "jeo-cli",
                bin,
                &auth_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if !out.stdout_truncated {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    let (li, dm, rp, acct) = parse_jeo_auth_status_text(&raw);
                    logged_in = li;
                    default_model = dm;
                    ready_providers = rp;
                    account_label = acct;
                }
            }
        }

        let mut models = Vec::new();
        let mut seen = BTreeSet::new();
        if logged_in {
            let prov_args = vec!["provider".to_string(), "list".to_string()];
            if let Ok(out) = run_cli_bounded(
                "jeo-cli",
                bin,
                &prov_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if out.status.success() && !out.stdout_truncated {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    for prov in parse_jeo_provider_list(&raw) {
                        if !ready_providers.contains(&prov) {
                            ready_providers.push(prov);
                        }
                    }
                }
            }
        }
        let mut default_model_available = false;
        if let Some(ref dm) = default_model {
            if validate_agent_model_id(dm).is_ok() && seen.insert(dm.clone()) {
                let dm_prefix = dm.split('/').next().unwrap_or("");
                let dm_avail = logged_in
                    && (ready_providers.is_empty()
                        || ready_providers.iter().any(|p| p == dm_prefix));
                default_model_available = dm_avail;
                models.push(AgentModelInfo {
                    agent: CliAgentKind::Jeo,
                    id: dm.clone(),
                    display_name: format!("{dm} (default)"),
                    source: ModelSource::Discovered,
                    available: dm_avail,
                    is_default: dm_avail,
                    roles: vec![AgentRole::Chat, AgentRole::Coding],
                    supports_thinking: true,
                    locked_reason: if dm_avail {
                        None
                    } else if logged_in {
                        Some(format!(
                            "Provider '{dm_prefix}' is not ready; configure it in `jeo auth login`"
                        ))
                    } else {
                        Some("Run `jeo auth login` to unlock".to_string())
                    },
                });
            }
        }
        for (id, display, thinking) in JEO_CATALOG {
            if !seen.insert((*id).to_string()) {
                continue;
            }
            let prov_prefix = id.split('/').next().unwrap_or("");
            let avail = logged_in
                && (ready_providers.is_empty() || ready_providers.iter().any(|p| p == prov_prefix));
            models.push(AgentModelInfo {
                agent: CliAgentKind::Jeo,
                id: (*id).to_string(),
                display_name: (*display).to_string(),
                source: ModelSource::Catalog,
                available: avail,
                is_default: avail
                    && !default_model_available
                    && models.iter().all(|m| !m.is_default),
                roles: vec![AgentRole::Chat, AgentRole::Coding],
                supports_thinking: *thinking,
                locked_reason: if avail {
                    None
                } else if logged_in {
                    Some(format!(
                        "Provider '{prov_prefix}' is not ready; configure it in `jeo auth login`"
                    ))
                } else {
                    Some("Run `jeo auth login` to unlock".to_string())
                },
            });
        }
        let note = if !ready_providers.is_empty() {
            Some(format!("Ready providers: {}", ready_providers.join(", ")))
        } else {
            None
        };
        let resolved_default = if default_model_available {
            default_model
        } else {
            models
                .iter()
                .find(|m| m.available)
                .map(|m| m.id.clone())
                .or(default_model)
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
            account_label,
            default_model: resolved_default,
            models,
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: true,
            auth_note: note,
            capabilities_override: None,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        self.login_argv_for_profile(false, false, None)
    }

    fn login_argv_for_profile(
        &self,
        _device_auth: bool,
        _isolated: bool,
        jeo_provider: Option<&str>,
    ) -> Vec<String> {
        let mut args = vec!["auth".to_string(), "login".to_string()];
        if let Some(prov) = jeo_provider.map(str::trim).filter(|p| !p.is_empty()) {
            args.push(prov.to_ascii_lowercase());
        }
        args
    }

    fn logout_argv(&self) -> Vec<String> {
        vec!["auth".to_string(), "logout".to_string()]
    }

    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let mut args = Vec::new();
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        if let Some(th) = map_jeo_thinking(requested_thinking) {
            args.push("--thinking".to_string());
            args.push(th.to_string());
        }
        // `jeo chat` is single-shot no-tools chat and empirically reads piped stdin.
        args.push("chat".to_string());
        Some(args)
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let model = validate_optional_model("jeo-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Jeo, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                provider: "jeo-cli",
                message: msg,
                retryable: false,
            })?;
        let requested_thinking = req.thinking.unwrap_or(ThinkingLevel::Auto);
        let args = self
            .build_chat_argv(req, model.as_deref(), None)
            .ok_or_else(|| AiError::Cli {
                provider: "jeo-cli",
                message: "failed to construct jeo chat argv".to_string(),
                retryable: false,
            })?;
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &build_claude_cli_stdin_prompt(req),
        );
        let cwd = req
            .workspace
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_dir());
        let timeout_secs = req
            .timeout_secs
            .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
            .clamp(1, MAX_CLI_TIMEOUT_SECS);
        emit_progress(
            req,
            TaskProgressSignal::Stage {
                stage: "calling_provider".to_string(),
                message: format!(
                    "calling jeo-cli ({})",
                    model.as_deref().unwrap_or("default")
                ),
            },
        );
        let out = run_cli_bounded_with_context(
            "jeo-cli",
            bin,
            &args,
            &env,
            cwd,
            Some(prompt.as_bytes()),
            timeout_secs,
            (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
            None,
            None,
        )?;
        parse_generic_cli_chat_output(
            "jeo-cli",
            ProviderKind::JeoCli,
            out,
            model.as_deref().unwrap_or("jeo-default"),
            requested_thinking,
        )
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        workspace: &Path,
        prompt: &str,
        thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = Vec::new();
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        if let Some(th) = map_jeo_thinking(thinking) {
            args.push("--thinking".to_string());
            args.push(th.to_string());
        }
        args.push("launch".to_string());
        args.push("--worktree".to_string());
        args.push(workspace.to_string_lossy().to_string());
        args.push(safe_prompt_arg(prompt));
        (args, false)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("jeo-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Jeo, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                provider: "jeo-cli",
                message: msg,
                retryable: false,
            })?;
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt),
        );
        let (args, _) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            &prompt,
            req.thinking,
            None,
            None,
        );
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "jeo-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            None,
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let resp = parse_generic_cli_coding_output(
            "jeo-cli",
            ProviderKind::JeoCli,
            out,
            model.as_deref().unwrap_or("jeo-default"),
            req.thinking,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id: None,
        })
    }
}

pub struct GeminiAdapter;

const GEMINI_CATALOG: &[(&str, &str, bool)] = &[
    ("gemini-2.5-pro", "Gemini 2.5 Pro", true),
    ("gemini-2.5-flash", "Gemini 2.5 Flash", true),
];

impl CliAgentAdapter for GeminiAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Gemini
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        GEMINI_CATALOG
    }

    fn default_model_hint(&self) -> &'static str {
        "gemini-2.5-pro"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::Gemini, None, profile_dir)
        else {
            return unavailable_probe(true, true, false);
        };
        let Ok(version) = probe_version("gemini-cli", bin, &env) else {
            return unavailable_probe(true, true, false);
        };
        let mut logged_in = false;
        let mut auth_method = None;
        let mut account_label = None;
        if profile_dir.is_some() {
            let status_args = vec!["auth".to_string(), "status".to_string()];
            if let Ok(out) = run_cli_bounded(
                "gemini-cli",
                bin,
                &status_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if out.status.success() {
                    let text = sanitize_output(&format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ));
                    let lower = text.to_ascii_lowercase();
                    if !lower.contains("not signed in") && !lower.contains("not logged in") {
                        logged_in = true;
                        auth_method = extract_auth_method_paren(&text)
                            .or_else(|| Some("cli_session".to_string()));
                        account_label = extract_signed_in_account(&text);
                    }
                }
            }
        }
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
            account_label,
            default_model: Some("gemini-2.5-pro".to_string()),
            models: build_catalog_models(CliAgentKind::Gemini, GEMINI_CATALOG, logged_in, None),
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: false,
            auth_note: Some("gemini CLI has no non-interactive auth status command; sign in interactively with `gemini`".to_string()),
            capabilities_override: None,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        Vec::new()
    }

    fn logout_argv(&self) -> Vec<String> {
        Vec::new()
    }

    fn build_chat_argv(
        &self,
        req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &build_claude_cli_stdin_prompt(req),
        );
        let mut args = vec![
            "-p".to_string(),
            safe_prompt_arg(&prompt),
            "--output-format".to_string(),
            "json".to_string(),
            "--approval-mode".to_string(),
            "plan".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        Some(args)
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let model = validate_optional_model("gemini-cli", req.model.as_deref())?;
        let env = build_cli_agent_env_with_profile(
            CliAgentKind::Gemini,
            None,
            req.profile_dir.as_deref(),
        )
        .map_err(|msg| AiError::Cli {
            provider: "gemini-cli",
            message: msg,
            retryable: false,
        })?;
        let args = self
            .build_chat_argv(req, model.as_deref(), None)
            .ok_or_else(|| AiError::Cli {
                provider: "gemini-cli",
                message: "failed to construct gemini chat argv".to_string(),
                retryable: false,
            })?;
        let out = run_cli_bounded_with_context(
            "gemini-cli",
            bin,
            &args,
            &env,
            req.workspace
                .as_deref()
                .map(Path::new)
                .filter(|p| p.is_dir()),
            None,
            req.timeout_secs
                .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
                .clamp(1, MAX_CLI_TIMEOUT_SECS),
            (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
            None,
            None,
        )?;
        parse_generic_cli_chat_output(
            "gemini-cli",
            ProviderKind::GeminiCli,
            out,
            model.as_deref().unwrap_or("gemini-2.5-pro"),
            req.thinking.unwrap_or(ThinkingLevel::Auto),
        )
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        _workspace: &Path,
        prompt: &str,
        _thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "-p".to_string(),
            safe_prompt_arg(prompt),
            "--output-format".to_string(),
            "json".to_string(),
            "--approval-mode".to_string(),
            "auto_edit".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        (args, false)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("gemini-cli", req.model.as_deref())?;
        let env = build_cli_agent_env_with_profile(
            CliAgentKind::Gemini,
            None,
            req.profile_dir.as_deref(),
        )
        .map_err(|msg| AiError::Cli {
            provider: "gemini-cli",
            message: msg,
            retryable: false,
        })?;
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt),
        );
        let (args, _) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            &prompt,
            req.thinking,
            None,
            None,
        );
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "gemini-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            None,
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let resp = parse_generic_cli_coding_output(
            "gemini-cli",
            ProviderKind::GeminiCli,
            out,
            model.as_deref().unwrap_or("gemini-2.5-pro"),
            req.thinking,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id: None,
        })
    }
}

pub struct OpenCodeAdapter;

impl CliAgentAdapter for OpenCodeAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::OpenCode
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        &[]
    }

    fn default_model_hint(&self) -> &'static str {
        "default"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::OpenCode, None, profile_dir)
        else {
            return unavailable_probe(false, true, true);
        };
        let Ok(version) = probe_version("opencode-cli", bin, &env) else {
            return unavailable_probe(false, true, true);
        };
        let auth_args_standalone = vec![
            "auth".to_string(),
            "list".to_string(),
            "--format".to_string(),
            "json".to_string(),
            "--standalone".to_string(),
        ];
        let auth_args = vec![
            "auth".to_string(),
            "list".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ];
        let parse_auth_out = |out: &crate::CliOutput| -> bool {
            if !out.status.success() || out.stdout_truncated {
                return false;
            }
            let raw = String::from_utf8_lossy(&out.stdout);
            matches!(serde_json::from_str::<Value>(raw.trim()), Ok(Value::Array(arr)) if !arr.is_empty())
        };
        let logged_in = if profile_dir.is_some() {
            match run_cli_bounded(
                "opencode-cli",
                bin,
                &auth_args_standalone,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                Ok(out) if out.status.success() => parse_auth_out(&out),
                _ => run_cli_bounded(
                    "opencode-cli",
                    bin,
                    &auth_args,
                    &env,
                    None,
                    None,
                    AGENT_PROBE_TIMEOUT_SECS,
                )
                .is_ok_and(|out| parse_auth_out(&out)),
            }
        } else {
            run_cli_bounded(
                "opencode-cli",
                bin,
                &auth_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            )
            .is_ok_and(|out| parse_auth_out(&out))
        };
        let mut models = Vec::new();
        if logged_in {
            let m_args = vec!["models".to_string()];
            if let Ok(out) = run_cli_bounded(
                "opencode-cli",
                bin,
                &m_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if out.status.success() && !out.stdout_truncated {
                    for line in String::from_utf8_lossy(&out.stdout).lines() {
                        let clean = sanitize_output(line);
                        if validate_agent_model_id(&clean).is_ok() {
                            models.push(AgentModelInfo {
                                agent: CliAgentKind::OpenCode,
                                id: clean.clone(),
                                display_name: clean,
                                source: ModelSource::Discovered,
                                available: true,
                                is_default: models.is_empty(),
                                roles: vec![AgentRole::Coding],
                                supports_thinking: false,
                                locked_reason: None,
                            });
                        }
                    }
                }
            }
        }
        let default_model = models.first().map(|m| m.id.clone());
        AgentProbeResult {
            installed: true,
            version,
            cli_session_logged_in: logged_in,
            auth_source: if logged_in {
                AuthSource::CliSession
            } else {
                AuthSource::None
            },
            auth_method: if logged_in {
                Some("opencode-auth".to_string())
            } else {
                None
            },
            account_label: None,
            default_model,
            models,
            supports_chat: false,
            supports_coding: true,
            supports_model_discovery: true,
            auth_note: Some(
                "Coding-only: opencode CLI lacks verified read-only/no-shell chat flags"
                    .to_string(),
            ),
            capabilities_override: None,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        vec!["auth".to_string(), "login".to_string()]
    }

    fn login_argv_for_profile(
        &self,
        _device_auth: bool,
        isolated: bool,
        _jeo_provider: Option<&str>,
    ) -> Vec<String> {
        let mut args = vec!["auth".to_string(), "login".to_string()];
        if isolated {
            args.push("--standalone".to_string());
        }
        args
    }

    fn logout_argv(&self) -> Vec<String> {
        vec!["auth".to_string(), "logout".to_string()]
    }

    fn chat(&self, _bin: &str, _req: &ChatRequest) -> Result<ChatResponse, AiError> {
        Err(AiError::Cli {
            provider: "opencode-cli",
            message: "opencode CLI does not provide a verified read-only / no-shell chat flag; use Coding role (`jeo-bot code --agent opencode`) with owner confirmation instead".to_string(),
            retryable: false,
        })
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        _workspace: &Path,
        prompt: &str,
        _thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "run".to_string(),
            "--format".to_string(),
            "json".to_string(),
            "--auto".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        args.push("--".to_string());
        args.push(prompt.to_string());
        (args, false)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("opencode-cli", req.model.as_deref())?;
        let env = build_cli_agent_env_with_profile(
            CliAgentKind::OpenCode,
            None,
            req.profile_dir.as_deref(),
        )
        .map_err(|msg| AiError::Cli {
            provider: "opencode-cli",
            message: msg,
            retryable: false,
        })?;
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt),
        );
        let (args, _) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            &prompt,
            req.thinking,
            None,
            None,
        );
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "opencode-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            None,
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let resp = parse_ndjson_cli_output(
            "opencode-cli",
            ProviderKind::OpenCodeCli,
            out,
            model.as_deref().unwrap_or("opencode-default"),
            req.thinking,
            true,
            parse_opencode_ndjson,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id: None,
        })
    }
}

pub struct PiAdapter;

impl CliAgentAdapter for PiAdapter {
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Pi
    }

    fn default_catalog_models(&self) -> &'static [(&'static str, &'static str, bool)] {
        &[]
    }

    fn default_model_hint(&self) -> &'static str {
        "default"
    }

    fn probe_with_profile(
        &self,
        bin: &str,
        _claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentProbeResult {
        let Ok(env) = build_cli_agent_env_with_profile(CliAgentKind::Pi, None, profile_dir) else {
            return unavailable_probe(true, true, false);
        };
        let Ok(version) = probe_version("pi-cli", bin, &env) else {
            return unavailable_probe(true, true, false);
        };
        let mut logged_in = false;
        let mut auth_method = None;
        let mut account_label = None;
        if profile_dir.is_some() {
            let status_args = vec!["auth".to_string(), "status".to_string()];
            if let Ok(out) = run_cli_bounded(
                "pi-cli",
                bin,
                &status_args,
                &env,
                None,
                None,
                AGENT_PROBE_TIMEOUT_SECS,
            ) {
                if out.status.success() {
                    let text = sanitize_output(&format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ));
                    let lower = text.to_ascii_lowercase();
                    if !lower.contains("not signed in") && !lower.contains("not logged in") {
                        logged_in = true;
                        auth_method = extract_auth_method_paren(&text)
                            .or_else(|| Some("cli_session".to_string()));
                        account_label = extract_signed_in_account(&text);
                    }
                }
            }
        }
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
            account_label,
            default_model: None,
            models: Vec::new(),
            supports_chat: true,
            supports_coding: true,
            supports_model_discovery: false,
            auth_note: Some(
                "pi CLI has no non-interactive auth status command; configure credentials via `pi`"
                    .to_string(),
            ),
            capabilities_override: None,
        }
    }

    fn login_argv(&self, _device_auth: bool) -> Vec<String> {
        Vec::new()
    }

    fn logout_argv(&self) -> Vec<String> {
        Vec::new()
    }

    fn build_chat_argv(
        &self,
        _req: &ChatRequest,
        model: Option<&str>,
        _out_file: Option<&Path>,
    ) -> Option<Vec<String>> {
        let mut args = vec![
            "-p".to_string(),
            "--mode".to_string(),
            "json".to_string(),
            "--no-session".to_string(),
            "--no-tools".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        Some(args)
    }

    fn chat(&self, bin: &str, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let model = validate_optional_model("pi-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Pi, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                    provider: "pi-cli",
                    message: msg,
                    retryable: false,
                })?;
        let args = self
            .build_chat_argv(req, model.as_deref(), None)
            .ok_or_else(|| AiError::Cli {
                provider: "pi-cli",
                message: "failed to construct pi chat argv".to_string(),
                retryable: false,
            })?;
        // `pi -p --mode json --no-session --no-tools` empirically accepts piped stdin.
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &build_claude_cli_stdin_prompt(req),
        );
        let out = run_cli_bounded_with_context(
            "pi-cli",
            bin,
            &args,
            &env,
            req.workspace
                .as_deref()
                .map(Path::new)
                .filter(|p| p.is_dir()),
            Some(prompt.as_bytes()),
            req.timeout_secs
                .unwrap_or(DEFAULT_CLI_TIMEOUT_SECS)
                .clamp(1, MAX_CLI_TIMEOUT_SECS),
            (!req.bot_slug.trim().is_empty()).then_some(req.bot_slug.as_str()),
            None,
            None,
        )?;
        parse_ndjson_cli_output(
            "pi-cli",
            ProviderKind::PiCli,
            out,
            model.as_deref().unwrap_or("pi-default"),
            req.thinking.unwrap_or(ThinkingLevel::Auto),
            false,
            parse_pi_ndjson,
        )
    }

    fn build_coding_argv(
        &self,
        model: Option<&str>,
        _workspace: &Path,
        _prompt: &str,
        _thinking: ThinkingLevel,
        _prompt_file: Option<&Path>,
        _output_file: Option<&Path>,
    ) -> (Vec<String>, bool) {
        let mut args = vec![
            "-p".to_string(),
            "--mode".to_string(),
            "json".to_string(),
            "--no-session".to_string(),
        ];
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        (args, true)
    }

    fn coding(&self, bin: &str, req: &CliCodingRequest) -> Result<CliCodingOutput, AiError> {
        let model = validate_optional_model("pi-cli", req.model.as_deref())?;
        let env =
            build_cli_agent_env_with_profile(CliAgentKind::Pi, None, req.profile_dir.as_deref())
                .map_err(|msg| AiError::Cli {
                    provider: "pi-cli",
                    message: msg,
                    retryable: false,
                })?;
        let prompt = compose_cli_prompt(
            &crate::merge_system_prompt_and_messages(&req.system_prompt, req.messages.as_deref()),
            &crate::build_history_stdin_prompt(req.messages.as_deref(), &req.user_prompt),
        );
        let (args, _) = self.build_coding_argv(
            model.as_deref(),
            &req.workspace,
            &prompt,
            req.thinking,
            None,
            None,
        );
        let start = Instant::now();
        let out = run_cli_bounded_with_context(
            "pi-cli",
            bin,
            &args,
            &env,
            Some(&req.workspace),
            Some(prompt.as_bytes()),
            req.timeout_secs.clamp(1, MAX_CLI_TIMEOUT_SECS),
            req.bot_slug.as_deref(),
            req.space_slug.as_deref(),
            req.jeo_bot_home.as_deref(),
        )?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let code = out.status.code().unwrap_or(1);
        let resp = parse_ndjson_cli_output(
            "pi-cli",
            ProviderKind::PiCli,
            out,
            model.as_deref().unwrap_or("pi-default"),
            req.thinking,
            true,
            parse_pi_ndjson,
        )?;
        Ok(CliCodingOutput {
            model: resp.model,
            output: resp.text,
            exit_code: code,
            latency_ms,
            native_session_id: None,
        })
    }
}

fn discover_claude_local_model(claude_config_dir: Option<&str>) -> Option<String> {
    let dir = claude_config_dir
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))?;
    let raw = fs::read_to_string(dir.join("settings.json")).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let model = val.get("model").and_then(Value::as_str)?.trim();
    validate_agent_model_id(model).ok()
}

fn discover_codex_local_model(codex_home: Option<&Path>) -> Option<String> {
    let dir = codex_home
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))?;
    let raw = fs::read_to_string(dir.join("config.toml")).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == "model" {
                let candidate = v
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'')
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim();
                if let Ok(ok) = validate_agent_model_id(candidate) {
                    return Some(ok);
                }
            }
        }
    }
    None
}

fn is_prose_model_token(id_raw: &str) -> bool {
    const PROSE_TOKENS: &[&str] = &[
        "well-known",
        "built-in",
        "up-to-date",
        "real-time",
        "sign-in",
        "log-in",
        "opt-in",
        "re-run",
        "non-empty",
        "read-only",
        "open-source",
        "auto-detect",
        "pre-release",
        "command-line",
        "multi-line",
        "not-found",
        "logged-in",
        "logged-out",
        "api-key",
        "auth-status",
    ];
    let lower = id_raw.to_ascii_lowercase();
    if PROSE_TOKENS.contains(&lower.as_str()) {
        return true;
    }
    // Reject pure-alpha hyphenated words without digits, slash, or known model prefixes.
    let has_digit = lower.bytes().any(|b| b.is_ascii_digit());
    let has_slash = lower.contains('/');
    let known_prefix = [
        "claude-", "gpt-", "gemini-", "grok-", "kimi-", "qwen", "llama", "deepseek", "mistral",
        "o1-", "o3-", "o4-", "codex-", "devin-", "sonnet", "opus", "haiku", "auto", "default",
    ]
    .iter()
    .any(|p| lower.starts_with(p));
    if !has_digit && !has_slash && !known_prefix {
        return true;
    }
    false
}

pub fn parse_discovered_models_output(
    agent: CliAgentKind,
    raw: &str,
    logged_in: bool,
    roles: Vec<AgentRole>,
) -> Vec<AgentModelInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let push_model = |out: &mut Vec<AgentModelInfo>,
                      seen: &mut BTreeSet<String>,
                      id_raw: &str,
                      display_opt: Option<&str>| {
        let id = id_raw.trim();
        if validate_agent_model_id(id).is_err() || !seen.insert(id.to_string()) {
            return;
        }
        let display = display_opt
            .map(sanitize_output)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.to_string());
        let is_default = out.is_empty();
        out.push(AgentModelInfo {
            agent,
            id: id.to_string(),
            display_name: display,
            source: ModelSource::Discovered,
            available: logged_in,
            is_default,
            roles: roles.clone(),
            supports_thinking: true,
            locked_reason: if logged_in {
                None
            } else {
                Some(format!("Run `{}` to unlock", agent.login_hint()))
            },
        });
    };

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            let arr_opt = val
                .as_array()
                .or_else(|| val.get("data").and_then(Value::as_array))
                .or_else(|| val.get("models").and_then(Value::as_array));
            if let Some(arr) = arr_opt {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_model(&mut out, &mut seen, s, None);
                    } else if let Some(id) = item.get("id").and_then(Value::as_str) {
                        let name = item
                            .get("display_name")
                            .or_else(|| item.get("name"))
                            .and_then(Value::as_str);
                        push_model(&mut out, &mut seen, id, name);
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
        }
    }

    for seg in trimmed.split(['\r', '\n']) {
        let clean = sanitize_output(seg);
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_ascii_lowercase();
        if lower.contains("fetching available models")
            || lower.contains("not logged in")
            || lower.contains("sign in")
            || lower.contains("please login")
            || lower.contains("well-known")
            || lower.starts_with("usage:")
            || lower.starts_with("available models")
            || lower.starts_with("error:")
            || lower.starts_with("unknown ")
            || lower.starts_with("note:")
            || lower.starts_with("warning:")
            || lower.contains("http://")
            || lower.contains("https://")
        {
            continue;
        }
        let mut parts = clean.splitn(2, char::is_whitespace);
        let Some(id_raw) = parts.next().map(str::trim) else {
            continue;
        };
        if !id_raw.contains('-')
            && !id_raw.contains('/')
            && !id_raw.bytes().any(|b| b.is_ascii_digit())
        {
            continue;
        }
        if id_raw.ends_with('.')
            || id_raw.ends_with('-')
            || id_raw.ends_with('/')
            || id_raw.ends_with(':')
            || id_raw.ends_with(',')
            || id_raw.ends_with(';')
        {
            continue;
        }
        if is_prose_model_token(id_raw) {
            continue;
        }
        push_model(&mut out, &mut seen, id_raw, parts.next());
    }
    out
}

pub fn probe_agent_models(
    agent: CliAgentKind,
    bin: &str,
    models_args: &[&str],
    env: &BTreeMap<String, String>,
    logged_in: bool,
    roles: Vec<AgentRole>,
) -> Vec<AgentModelInfo> {
    if !logged_in || models_args.is_empty() {
        return Vec::new();
    }
    let args: Vec<String> = models_args.iter().map(|s| (*s).to_string()).collect();
    let probe_dir = ProbeTempDir::create();
    let cwd = probe_dir.as_ref().map(ProbeTempDir::path);
    let Ok(out) = run_cli_bounded(
        agent.provider_name(),
        bin,
        &args,
        env,
        cwd,
        None,
        AGENT_PROBE_TIMEOUT_SECS,
    ) else {
        return Vec::new();
    };
    drop(probe_dir);
    if !out.status.success() || out.stdout_truncated {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    parse_discovered_models_output(agent, &raw, logged_in, roles)
}

pub(crate) fn unavailable_probe(
    supports_chat: bool,
    supports_coding: bool,
    supports_model_discovery: bool,
) -> AgentProbeResult {
    AgentProbeResult {
        installed: false,
        version: None,
        cli_session_logged_in: false,
        auth_source: AuthSource::None,
        auth_method: None,
        account_label: None,
        default_model: None,
        models: Vec::new(),
        supports_chat,
        supports_coding,
        supports_model_discovery,
        auth_note: None,
        capabilities_override: None,
    }
}

fn parse_generic_cli_coding_output(
    provider_label: &'static str,
    provider_kind: ProviderKind,
    out: crate::CliOutput,
    fallback_model: &str,
    thinking: ThinkingLevel,
) -> Result<ChatResponse, AiError> {
    parse_generic_cli_output_inner(
        provider_label,
        provider_kind,
        out,
        fallback_model,
        thinking,
        true,
    )
}

fn parse_generic_cli_chat_output(
    provider_label: &'static str,
    provider_kind: ProviderKind,
    out: crate::CliOutput,
    fallback_model: &str,
    thinking: ThinkingLevel,
) -> Result<ChatResponse, AiError> {
    parse_generic_cli_output_inner(
        provider_label,
        provider_kind,
        out,
        fallback_model,
        thinking,
        false,
    )
}

fn parse_generic_cli_output_inner(
    provider_label: &'static str,
    provider_kind: ProviderKind,
    out: crate::CliOutput,
    fallback_model: &str,
    thinking: ThinkingLevel,
    is_coding: bool,
) -> Result<ChatResponse, AiError> {
    if out.stdout_truncated || out.stderr_truncated {
        return Err(AiError::BadResponse {
            provider: provider_label,
            message: format!("CLI output exceeded {MAX_CLI_OUTPUT_BYTES} byte limit"),
        });
    }
    let stdout_s = String::from_utf8_lossy(&out.stdout);
    let stderr_s = String::from_utf8_lossy(&out.stderr);
    let trimmed = stdout_s.trim();

    if let Some(val) = parse_first_json_object(trimmed) {
        let is_err = val
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || val.get("status").and_then(Value::as_str).is_some_and(|s| {
                s.eq_ignore_ascii_case("error") || s.eq_ignore_ascii_case("failed")
            });
        if is_err || !out.status.success() {
            let raw_err = extract_json_text_field(&val)
                .or_else(|| val.get("error").and_then(Value::as_str).map(str::to_string))
                .or_else(|| {
                    let s = stderr_s.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    }
                })
                .unwrap_or_else(|| format!("{provider_label} exited with status {}", out.status));
            let retryable = if is_coding {
                false
            } else {
                out.status.code() == Some(2)
                    || is_retryable_cli_error_raw(&raw_err)
                    || is_retryable_cli_error_raw(&stderr_s)
            };
            return Err(AiError::Cli {
                provider: provider_label,
                message: sanitize_output(&raw_err),
                retryable,
            });
        }
        let text = extract_json_text_field(&val)
            .map(|t| sanitize_output(&t))
            .ok_or_else(|| {
                if is_coding {
                    unparsed_exit_zero_err(provider_label)
                } else {
                    AiError::BadResponse {
                        provider: provider_label,
                        message: "JSON response missing assistant text field".to_string(),
                    }
                }
            })?;
        let model = val
            .get("model")
            .and_then(Value::as_str)
            .map(sanitize_output)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                val.get("modelUsage")
                    .and_then(Value::as_object)
                    .and_then(|m| m.keys().next().cloned())
            })
            .unwrap_or_else(|| fallback_model.to_string());
        return Ok(ChatResponse {
            provider: provider_kind,
            model,
            text,
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(thinking),
            thinking_note: None,
            tool_calls: Vec::new(),
            stop_reason: None,
            account_rotation: None,
            usage: None,
            review_status: None,
            native_session_id: None,
            needs_confirm: false,
        });
    }

    if out.status.success() && !trimmed.is_empty() && !trimmed.starts_with('{') {
        return Ok(ChatResponse {
            provider: provider_kind,
            model: fallback_model.to_string(),
            text: sanitize_output(trimmed),
            dry_run: false,
            budget: None,
            router_trace: None,
            thinking_level: Some(thinking),
            thinking_note: None,
            tool_calls: Vec::new(),
            stop_reason: None,
            account_rotation: None,
            usage: None,
            review_status: None,
            native_session_id: None,
            needs_confirm: false,
        });
    }

    if out.status.success() && is_coding {
        return Err(unparsed_exit_zero_err(provider_label));
    }

    let err_raw = if !stderr_s.trim().is_empty() {
        stderr_s.trim()
    } else if !trimmed.is_empty() {
        trimmed
    } else {
        "CLI exited without output"
    };
    let retryable = if is_coding {
        false
    } else {
        out.status.code() == Some(2) || is_retryable_cli_error_raw(err_raw)
    };
    Err(AiError::Cli {
        provider: provider_label,
        message: sanitize_output(err_raw),
        retryable,
    })
}

fn global_login_cache() -> &'static Mutex<Option<(Instant, LoginRouterSnapshot)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, LoginRouterSnapshot)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Default)]
pub struct AgentLoginManager {
    overrides: AgentBinaryOverrides,
}

impl AgentLoginManager {
    pub fn new(overrides: AgentBinaryOverrides) -> Self {
        Self { overrides }
    }

    pub fn default_manager() -> Self {
        Self {
            overrides: AgentBinaryOverrides::default(),
        }
    }

    pub fn discover(&self, refresh: bool, claude_config_dir: Option<&str>) -> LoginRouterSnapshot {
        self.discover_with_profiles(refresh, claude_config_dir, &BTreeMap::new())
    }

    pub fn discover_with_profiles(
        &self,
        refresh: bool,
        claude_config_dir: Option<&str>,
        active_profiles: &BTreeMap<CliAgentKind, PathBuf>,
    ) -> LoginRouterSnapshot {
        let use_cache = !refresh
            && self.overrides.bins.is_empty()
            && self.overrides.orca_bin == DEFAULT_ORCA_BIN
            && claude_config_dir.is_none()
            && active_profiles.is_empty();
        if use_cache {
            if let Some((ts, snap)) = global_login_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                if ts.elapsed() < LOGIN_CACHE_TTL {
                    return snap.clone();
                }
            }
        }
        let snap = self.discover_uncached(claude_config_dir, active_profiles);
        if use_cache {
            *global_login_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), snap.clone()));
        }
        snap
    }

    pub fn invalidate_cache() {
        *global_login_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn discover_uncached(
        &self,
        claude_config_dir: Option<&str>,
        active_profiles: &BTreeMap<CliAgentKind, PathBuf>,
    ) -> LoginRouterSnapshot {
        let orca_bridge = self.overrides.orca_bridge();
        let (orca_snap, probes): (OrcaBridgeSnapshot, Vec<(CliAgentKind, AgentProbeResult)>) =
            std::thread::scope(|s| {
                let orca_handle = s.spawn(|| orca_bridge.list_accounts());
                let agent_handles: Vec<_> = CliAgentKind::ALL
                    .iter()
                    .copied()
                    .map(|kind| {
                        let bin = self.overrides.resolve_bin(kind);
                        let profile_dir = active_profiles.get(&kind).cloned();
                        s.spawn(move || {
                            let adapter = adapter_for(kind);
                            (
                                kind,
                                adapter.probe_with_profile(
                                    &bin,
                                    claude_config_dir,
                                    profile_dir.as_deref(),
                                ),
                            )
                        })
                    })
                    .collect();
                let orca_res = orca_handle.join().unwrap_or_default();
                let mut results = Vec::with_capacity(agent_handles.len());
                for h in agent_handles {
                    if let Ok(item) = h.join() {
                        results.push(item);
                    }
                }
                (orca_res, results)
            });

        let mut agents = Vec::with_capacity(probes.len());
        let mut logged_in_agents = Vec::new();
        let mut total_available_models = 0usize;

        for (kind, probe) in probes {
            let orca_entry = orca_snap.by_agent.get(&kind);
            let status = merge_probe_and_orca(kind, probe, orca_entry);
            if status.logged_in {
                logged_in_agents.push(kind);
            }
            total_available_models += status.models.iter().filter(|m| m.available).count();
            agents.push(status);
        }

        LoginRouterSnapshot {
            checked_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            orca_available: orca_snap.available,
            orca_error: orca_snap.error,
            agents,
            logged_in_agents,
            total_available_models,
        }
    }

    pub fn find_agents_for_model(
        &self,
        model: &str,
        snap: &LoginRouterSnapshot,
    ) -> Vec<CliAgentKind> {
        let mut exact = Vec::new();
        for st in &snap.agents {
            if st.models.iter().any(|m| m.id == model) {
                exact.push(st.agent);
            }
        }
        if !exact.is_empty() {
            return exact;
        }
        let lower = model.trim().to_ascii_lowercase();
        if lower.starts_with("antigravity/")
            || lower.starts_with("openai/")
            || lower.starts_with("anthropic/")
        {
            vec![CliAgentKind::Jeo]
        } else if lower.starts_with("claude-")
            || matches!(lower.as_str(), "sonnet" | "opus" | "haiku")
        {
            vec![CliAgentKind::Claude]
        } else if lower.starts_with("gpt-")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
            || lower.contains("codex")
        {
            vec![CliAgentKind::Codex]
        } else if lower.starts_with("gemini-4")
            || lower.starts_with("gemini-neon")
            || lower.starts_with("gemini-helium")
            || lower.starts_with("gemini-carbon")
            || lower.starts_with("gemini-hydrogen")
        {
            vec![CliAgentKind::Agy]
        } else if lower.starts_with("gemini-2.") || lower.starts_with("gemini-3.") {
            vec![CliAgentKind::Gemini]
        } else {
            Vec::new()
        }
    }

    pub fn probe_single(
        &self,
        kind: CliAgentKind,
        claude_config_dir: Option<&str>,
    ) -> AgentAuthStatus {
        self.probe_single_with_profile(kind, claude_config_dir, None)
    }

    pub fn probe_single_with_profile(
        &self,
        kind: CliAgentKind,
        claude_config_dir: Option<&str>,
        profile_dir: Option<&Path>,
    ) -> AgentAuthStatus {
        let orca_snap = self.overrides.orca_bridge().list_accounts();
        let adapter = adapter_for(kind);
        let bin = self.overrides.resolve_bin(kind);
        let probe = adapter.probe_with_profile(&bin, claude_config_dir, profile_dir);
        merge_probe_and_orca(kind, probe, orca_snap.by_agent.get(&kind))
    }

    pub fn run_login_in_profile(
        &self,
        agent: CliAgentKind,
        profile_dir: Option<&Path>,
        jeo_provider: Option<&str>,
        device_auth: bool,
        stdout_to_stderr: bool,
    ) -> Result<i32, AiError> {
        let adapter = adapter_for(agent);
        let isolated = profile_dir.is_some();
        let argv = adapter.login_argv_for_profile(device_auth, isolated, jeo_provider);
        if argv.is_empty() && !isolated {
            return Err(AiError::Cli {
                provider: agent.provider_name(),
                message: format!(
                    "agent '{}' has no automated login subcommand; run `{}` directly",
                    agent.as_str(),
                    agent.login_hint()
                ),
                retryable: false,
            });
        }
        let env = build_cli_agent_env_with_profile(agent, None, profile_dir).map_err(|msg| {
            AiError::Cli {
                provider: agent.provider_name(),
                message: msg,
                retryable: false,
            }
        })?;
        let stdout_cfg = if stdout_to_stderr {
            Stdio::from(std::io::stderr())
        } else {
            Stdio::inherit()
        };
        let bin = self.overrides.resolve_bin(agent);
        let env = env_with_bin_dir_in_path(&bin, &env);
        let mut child = {
            let _spawn_guard = crate::spawn_lock();
            Command::new(&bin)
                .args(&argv)
                .env_clear()
                .envs(&env)
                .stdin(Stdio::inherit())
                .stdout(stdout_cfg)
                .stderr(Stdio::inherit())
                .spawn()
        }
        .map_err(|e| AiError::Cli {
            provider: agent.provider_name(),
            message: format!("failed to spawn '{bin}': {e}"),
            retryable: false,
        })?;
        let status = child.wait().map_err(|e| AiError::Cli {
            provider: agent.provider_name(),
            message: format!("failed waiting for '{bin}': {e}"),
            retryable: false,
        })?;
        Self::invalidate_cache();
        Ok(status.code().unwrap_or(1))
    }

    pub fn run_login(
        &self,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
    ) -> Result<i32, AiError> {
        self.run_login_with_stdio(agent, via_orca, device_auth, false)
    }

    pub fn run_login_with_stdio(
        &self,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
        stdout_to_stderr: bool,
    ) -> Result<i32, AiError> {
        let code = if via_orca {
            self.overrides
                .orca_bridge()
                .add_account_interactive_with_stdio(agent, stdout_to_stderr)?
        } else {
            let adapter = adapter_for(agent);
            let argv = adapter.login_argv(device_auth);
            if argv.is_empty() {
                return Err(AiError::Cli {
                    provider: agent.provider_name(),
                    message: format!(
                        "agent '{}' has no automated login subcommand; run `{}` directly",
                        agent.as_str(),
                        agent.login_hint()
                    ),
                    retryable: false,
                });
            }
            let env = build_cli_agent_env(agent, None).map_err(|msg| AiError::Cli {
                provider: agent.provider_name(),
                message: msg,
                retryable: false,
            })?;
            let stdout_cfg = if stdout_to_stderr {
                Stdio::from(std::io::stderr())
            } else {
                Stdio::inherit()
            };
            let bin = self.overrides.resolve_bin(agent);
            let env = env_with_bin_dir_in_path(&bin, &env);
            let mut child = {
                let _spawn_guard = crate::spawn_lock();
                Command::new(&bin)
                    .args(&argv)
                    .env_clear()
                    .envs(&env)
                    .stdin(Stdio::inherit())
                    .stdout(stdout_cfg)
                    .stderr(Stdio::inherit())
                    .spawn()
            }
            .map_err(|e| AiError::Cli {
                provider: agent.provider_name(),
                message: format!("failed to spawn '{bin}': {e}"),
                retryable: false,
            })?;
            let status = child.wait().map_err(|e| AiError::Cli {
                provider: agent.provider_name(),
                message: format!("failed waiting for '{bin}': {e}"),
                retryable: false,
            })?;
            status.code().unwrap_or(1)
        };
        Self::invalidate_cache();
        Ok(code)
    }

    pub fn run_logout(&self, agent: CliAgentKind) -> Result<i32, AiError> {
        self.run_logout_with_stdio(agent, false)
    }

    pub fn run_logout_with_stdio(
        &self,
        agent: CliAgentKind,
        stdout_to_stderr: bool,
    ) -> Result<i32, AiError> {
        let adapter = adapter_for(agent);
        let argv = adapter.logout_argv();
        if argv.is_empty() {
            return Err(AiError::Cli {
                provider: agent.provider_name(),
                message: format!(
                    "agent '{}' has no automated logout subcommand",
                    agent.as_str()
                ),
                retryable: false,
            });
        }
        let env = build_cli_agent_env(agent, None).map_err(|msg| AiError::Cli {
            provider: agent.provider_name(),
            message: msg,
            retryable: false,
        })?;
        let stdout_cfg = if stdout_to_stderr {
            Stdio::from(std::io::stderr())
        } else {
            Stdio::inherit()
        };
        let bin = self.overrides.resolve_bin(agent);
        let env = env_with_bin_dir_in_path(&bin, &env);
        let mut child = {
            let _spawn_guard = crate::spawn_lock();
            Command::new(&bin)
                .args(&argv)
                .env_clear()
                .envs(&env)
                .stdin(Stdio::inherit())
                .stdout(stdout_cfg)
                .stderr(Stdio::inherit())
                .spawn()
        }
        .map_err(|e| AiError::Cli {
            provider: agent.provider_name(),
            message: format!("failed to spawn '{bin}': {e}"),
            retryable: false,
        })?;
        let status = child.wait().map_err(|e| AiError::Cli {
            provider: agent.provider_name(),
            message: format!("failed waiting for '{bin}': {e}"),
            retryable: false,
        })?;
        Self::invalidate_cache();
        Ok(status.code().unwrap_or(1))
    }

    pub fn execute_chat(
        &self,
        agent: CliAgentKind,
        req: &ChatRequest,
    ) -> Result<ChatResponse, AiError> {
        let adapter = adapter_for(agent);
        let bin = self.overrides.resolve_bin(agent);
        adapter.chat(&bin, req)
    }

    pub fn build_coding_plan(
        &self,
        agent: CliAgentKind,
        model: Option<&str>,
        workspace: &Path,
        prompt: &str,
        thinking: ThinkingLevel,
        requires_confirmation: bool,
    ) -> Result<CodingExecutionPlan, AiError> {
        let clean_model = validate_optional_model(agent.provider_name(), model)?;
        let adapter = adapter_for(agent);
        let effective_model = clean_model
            .clone()
            .unwrap_or_else(|| adapter.default_model_hint().to_string());
        let (argv, uses_stdin) = adapter.build_coding_argv(
            clean_model.as_deref(),
            workspace,
            "<prompt>",
            thinking,
            None,
            None,
        );
        let _ = prompt;
        let mut command_preview = Vec::with_capacity(argv.len() + 2);
        command_preview.push(agent.as_str().to_string());
        for arg in argv {
            command_preview.push(sanitize_output(&arg));
        }
        if uses_stdin {
            command_preview.push("[prompt via stdin]".to_string());
        }
        Ok(CodingExecutionPlan {
            agent,
            provider: agent.provider_name().to_string(),
            model: effective_model,
            workspace: workspace.to_string_lossy().to_string(),
            role: AgentRole::Coding,
            thinking,
            command_preview,
            requires_confirmation,
        })
    }

    pub fn execute_coding(
        &self,
        agent: CliAgentKind,
        req: &CliCodingRequest,
    ) -> Result<CliCodingOutput, AiError> {
        let adapter = adapter_for(agent);
        let bin = self.overrides.resolve_bin(agent);
        adapter.coding(&bin, req)
    }
}

fn merge_probe_and_orca(
    kind: CliAgentKind,
    probe: AgentProbeResult,
    orca_entry: Option<&OrcaProviderAccounts>,
) -> AgentAuthStatus {
    let orca_accounts = orca_entry.map(|e| e.accounts.clone()).unwrap_or_default();
    let orca_active_account = orca_entry.and_then(|e| e.active_label.clone());
    // Direct CLI execution by jeo-bot uses the CLI's own login session — NEVER fake logged_in=true
    // when Orca holds a managed account but direct CLI status reports signed out.
    let logged_in = probe.installed && probe.cli_session_logged_in;
    let mut auth_note = probe.auth_note;
    let remediation = if !probe.installed {
        Some(format!(
            "Install `{}` and ensure it is on PATH.",
            kind.as_str()
        ))
    } else if !probe.cli_session_logged_in {
        if !orca_accounts.is_empty() {
            let extra = format!(
                "Orca has {} managed account(s) for '{}', but direct `{}` CLI session is not logged in. Orca account selection applies to Orca launches, not direct jeo-bot CLI spawns.",
                orca_accounts.len(),
                kind.as_str(),
                kind.as_str()
            );
            auth_note = Some(match auth_note {
                Some(prev) => format!("{prev}; {extra}"),
                None => extra,
            });
        }
        Some(format!(
            "Run `jeo-bot auth login {}` (or `{}`).",
            kind.as_str(),
            kind.login_hint()
        ))
    } else {
        None
    };
    let models = if probe.models.is_empty() {
        build_catalog_models(
            kind,
            adapter_for(kind).default_catalog_models(),
            logged_in,
            probe.default_model.as_deref(),
        )
    } else {
        probe.models
    };
    AgentAuthStatus {
        agent: kind,
        display_name: kind.display_name().to_string(),
        installed: probe.installed,
        version: probe.version,
        logged_in,
        cli_session_logged_in: probe.cli_session_logged_in,
        auth_source: probe.auth_source,
        auth_method: probe.auth_method,
        account_label: probe.account_label,
        default_model: probe.default_model,
        models,
        orca_accounts,
        orca_active_account,
        orca_selection_applies_to_direct_cli: false,
        managed_accounts: Vec::new(),
        active_managed_account: None,
        auth_note,
        remediation,
        supports_chat: probe.supports_chat,
        supports_coding: probe.supports_coding,
        supports_model_discovery: probe.supports_model_discovery,
        is_acp: kind.is_acp(),
        auto_switch_eligible: kind.supports_auto_switch(),
        capabilities: probe
            .capabilities_override
            .unwrap_or_else(|| kind.session_capabilities()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_stub_dir(name: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-agents-{}-{}-{id}",
            std::process::id(),
            name
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_exec(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().to_string()
    }

    #[test]
    fn parses_agy_models_spinner_jeo_status_and_orca_json_ignoring_home() {
        let raw_agy = "\r⠋ Fetching available models...\r⠙ Fetching available models...\rgemini-4-neon-high            Gemini Neon (High)\ngemini-4-carbon-low           Gemini Carbon (Low)\n";
        let models = parse_agy_models_output(raw_agy, true);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-4-neon-high");
        assert_eq!(models[0].source, ModelSource::Discovered);
        assert!(models[0].is_default);
        assert!(models[0].available);

        // Keyless-only providers MUST NOT count as logged-in in jeo status --json.
        let jeo_keyless = r#"{"version":"1.0.30","defaultModel":"ollama/llama3","providers":[{"name":"ollama","ready":true,"authKind":"keyless"},{"name":"openai","ready":false,"authKind":"none","loggedIn":false}]}"#;
        let parsed_keyless = parse_jeo_status_json(jeo_keyless).unwrap();
        assert!(!parsed_keyless.logged_in);

        let jeo_authed = r#"{"version":"1.0.30","defaultModel":"antigravity/gemini-4-neon-high","providers":[{"name":"antigravity","ready":true,"authKind":"oauth","loggedIn":true}]}"#;
        let parsed_ok = parse_jeo_status_json(jeo_authed).unwrap();
        assert_eq!(parsed_ok.version.as_deref(), Some("1.0.30"));
        assert!(parsed_ok.logged_in);
        assert_eq!(
            parsed_ok.default_model.as_deref(),
            Some("antigravity/gemini-4-neon-high")
        );
        assert_eq!(parsed_ok.ready_providers, vec!["antigravity"]);
        assert_eq!(parsed_ok.auth_kind.as_deref(), Some("oauth"));

        let orca_raw = r#"{
            "ok": true,
            "result": {
                "claude": {
                    "accounts": [{
                        "id": "acct-1",
                        "email": "alice@example.test",
                        "authMethod": "subscription-oauth",
                        "home": "/secret/private/orca/profile"
                    }],
                    "activeAccountId": "acct-1"
                },
                "codex": {
                    "accounts": [{
                        "id": "acct-2",
                        "email": "bob@example.test",
                        "workspaceLabel": "Work"
                    }],
                    "activeAccountId": "acct-2"
                },
                "antigravity": {
                    "accounts": [{
                        "id": "acct-3",
                        "email": "carol@example.test"
                    }],
                    "activeAccountId": "acct-3",
                    "selectedAccountId": "acct-3"
                }
            }
        }"#;
        let snap = crate::orca_bridge::parse_orca_account_list_json(orca_raw);
        assert!(snap.available);
        let serialized = serde_json::to_string(&snap).unwrap();
        assert!(!serialized.contains("/secret/private/orca/profile"));
        assert_eq!(
            snap.by_agent[&CliAgentKind::Claude].active_label.as_deref(),
            Some("alice@example.test")
        );
        assert_eq!(
            snap.by_agent[&CliAgentKind::Agy].active_label.as_deref(),
            Some("carol@example.test")
        );
    }

    #[cfg(unix)]
    #[test]
    fn mock_cli_discovery_honest_orca_mismatch_and_graceful_degradation() {
        let dir = make_stub_dir("discover");
        let agy_bin = write_exec(
            &dir,
            "agy",
            r#"case "${1:-}" in
  --version) echo "1.6.4";;
  login) echo "Signed in as alice@example.test (Google OAuth).";;
  models) printf '\r⠋ Fetching available models...\rgemini-4-neon-high  Gemini Neon (High)\n';;
esac"#,
        );
        let claude_bin = write_exec(
            &dir,
            "claude",
            r#"case "${1:-}" in
  --version) echo "2.1.354 (Claude Code)";;
  auth) echo '{"loggedIn":false,"authMethod":"none"}'; exit 1;;
  --help) echo "--effort";;
esac"#,
        );
        let codex_bin = write_exec(
            &dir,
            "codex",
            r#"case "${1:-}" in
  --version) echo "codex-cli 0.172.0";;
  login) echo "Logged in using ChatGPT";;
esac"#,
        );
        let jeo_bin = write_exec(
            &dir,
            "jeo",
            r#"case "${1:-}" in
  --version) echo "jeo v1.0.30";;
  status) echo '{"version":"1.0.30","defaultModel":"openai/gpt-5.4","providers":[{"name":"openai","ready":true,"authKind":"oauth","loggedIn":true}]}';;
  provider) echo "No custom providers registered.";;
esac"#,
        );
        let orca_bin = write_exec(
            &dir,
            "orca",
            r#"echo '{"ok":true,"result":{"claude":{"accounts":[{"id":"c1","email":"bob@example.test"}],"activeAccountId":"c1"},"codex":{"accounts":[],"activeAccountId":null},"antigravity":{"accounts":[],"activeAccountId":null}}}'"#,
        );

        let mut overrides = AgentBinaryOverrides::default();
        for kind in CliAgentKind::ALL {
            overrides = overrides.with_bin(
                kind,
                dir.join(format!("missing-{}", kind.as_str()))
                    .to_string_lossy(),
            );
        }
        let overrides = overrides
            .with_bin(CliAgentKind::Agy, &agy_bin)
            .with_bin(CliAgentKind::Claude, &claude_bin)
            .with_bin(CliAgentKind::Codex, &codex_bin)
            .with_bin(CliAgentKind::Jeo, &jeo_bin)
            .with_orca_bin(&orca_bin);

        let snap = AgentLoginManager::new(overrides.clone()).discover(true, None);
        assert!(snap.orca_available);
        let agy = snap
            .agents
            .iter()
            .find(|a| a.agent == CliAgentKind::Agy)
            .unwrap();
        assert!(agy.logged_in);
        assert_eq!(agy.account_label.as_deref(), Some("alice@example.test"));
        assert_eq!(agy.models[0].source, ModelSource::Discovered);

        // Claude has Orca account, but direct CLI is signed out -> MUST report logged_in=false!
        let claude = snap
            .agents
            .iter()
            .find(|a| a.agent == CliAgentKind::Claude)
            .unwrap();
        assert!(!claude.logged_in);
        assert!(!claude.cli_session_logged_in);
        assert!(!claude.orca_selection_applies_to_direct_cli);
        assert_eq!(claude.orca_accounts.len(), 1);
        assert!(claude
            .auth_note
            .as_deref()
            .unwrap_or("")
            .contains("Orca has 1 managed account"));
        assert!(claude
            .models
            .iter()
            .all(|m| !m.available && m.source == ModelSource::Catalog));

        let codex = snap
            .agents
            .iter()
            .find(|a| a.agent == CliAgentKind::Codex)
            .unwrap();
        assert!(codex.logged_in);
        assert!(codex
            .models
            .iter()
            .any(|m| m.source == ModelSource::Catalog && m.available));

        let jeo = snap
            .agents
            .iter()
            .find(|a| a.agent == CliAgentKind::Jeo)
            .unwrap();
        assert!(jeo.logged_in);
        assert_eq!(jeo.default_model.as_deref(), Some("openai/gpt-5.4"));
        assert_eq!(jeo.models[0].source, ModelSource::Discovered);

        // Graceful degradation when Orca binary is missing
        let no_orca = overrides.with_orca_bin(dir.join("missing-orca").to_string_lossy());
        let snap2 = AgentLoginManager::new(no_orca).discover(true, None);
        assert!(!snap2.orca_available);
        assert!(snap2.orca_error.is_some());
        assert!(snap2.logged_in_agents.contains(&CliAgentKind::Agy));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn dual_role_flags_secret_redaction_and_timeout_reap() {
        let dir = make_stub_dir("roles");
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();

        let agy_bin = write_exec(
            &dir,
            "agy",
            r#"if [ "${1:-}" = "-p" ] && [ "${2:-}" = "--output-format" ]; then
  echo 'error: -p took "--output-format" as its prompt' >&2
  exit 2
fi
ESC=$(printf '%s' "$*" | sed 's/\\/\\\\/g; s/"/\\"/g')
printf '{"status":"SUCCESS","response":"AGY:%s","model":"gemini-4-neon-high"}\n' "$ESC""#,
        );
        let codex_bin = write_exec(
            &dir,
            "codex",
            r#"cat >/dev/null
ESC=$(printf '%s' "$*" | sed 's/\\/\\\\/g; s/"/\\"/g')
printf '{"type":"item.completed","item":{"type":"agent_message","text":"CODEX:%s"}}\n' "$ESC""#,
        );
        let jeo_bin = write_exec(
            &dir,
            "jeo",
            r#"if [ "${1:-}" = "chat" ]; then
  PROMPT=$(cat)
  printf 'JEO:%s:%s\n' "$*" "$PROMPT"
else
  printf 'JEO:%s\n' "$*"
fi"#,
        );
        let secret_bin = write_exec(
            &dir,
            "agy-secret",
            r#"printf 'failed with %s-%s\n' "sk-ant" "api03-SUPERSECRET1234567890" >&2
exit 1"#,
        );
        let slow_bin = write_exec(&dir, "codex-slow", "exec sleep 3");

        let overrides = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, &agy_bin)
            .with_bin(CliAgentKind::Codex, &codex_bin)
            .with_bin(CliAgentKind::Jeo, &jeo_bin);
        let mgr = AgentLoginManager::new(overrides);

        // Chat role uses read-only flags
        let agy_chat = mgr
            .execute_chat(
                CliAgentKind::Agy,
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    model: Some("gemini-4-neon-high".into()),
                    thinking: Some(ThinkingLevel::High),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(agy_chat.text.contains("--mode plan"));
        assert!(agy_chat.text.contains("--sandbox"));

        let codex_chat = mgr
            .execute_chat(
                CliAgentKind::Codex,
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    model: Some("gpt-5.3-codex".into()),
                    thinking: Some(ThinkingLevel::Medium),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(codex_chat.text.contains("--sandbox read-only"));

        let jeo_chat = mgr
            .execute_chat(
                CliAgentKind::Jeo,
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "--flag-like".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(jeo_chat.text.contains("chat:--flag-like"));

        // Coding role uses workspace-write flags
        let agy_code = mgr
            .execute_coding(
                CliAgentKind::Agy,
                &CliCodingRequest {
                    model: Some("gemini-4-neon-high".into()),
                    workspace: ws.clone(),
                    system_prompt: String::new(),
                    user_prompt: "fix".into(),
                    thinking: ThinkingLevel::High,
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
            .unwrap();
        assert!(agy_code.output.contains("--mode accept-edits"));
        assert!(agy_code.output.contains("--add-dir"));

        let codex_code = mgr
            .execute_coding(
                CliAgentKind::Codex,
                &CliCodingRequest {
                    model: Some("gpt-5.3-codex".into()),
                    workspace: ws.clone(),
                    system_prompt: String::new(),
                    user_prompt: "fix".into(),
                    thinking: ThinkingLevel::High,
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
            .unwrap();
        assert!(codex_code.output.contains("--sandbox workspace-write"));
        assert!(codex_code.output.contains("-C"));

        let jeo_code = mgr
            .execute_coding(
                CliAgentKind::Jeo,
                &CliCodingRequest {
                    model: None,
                    workspace: ws.clone(),
                    system_prompt: String::new(),
                    user_prompt: "fix".into(),
                    thinking: ThinkingLevel::Medium,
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
            .unwrap();
        assert!(jeo_code.output.contains("launch --worktree"));

        // Secret redaction on stderr
        let sec_mgr = AgentLoginManager::new(
            AgentBinaryOverrides::default().with_bin(CliAgentKind::Agy, &secret_bin),
        );
        let err = sec_mgr
            .execute_chat(
                CliAgentKind::Agy,
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(!err.to_string().contains("SUPERSECRET1234567890"));

        // Timeout reaps child cleanly
        let slow_mgr = AgentLoginManager::new(
            AgentBinaryOverrides::default().with_bin(CliAgentKind::Codex, &slow_bin),
        );
        let start = Instant::now();
        let terr = slow_mgr
            .execute_coding(
                CliAgentKind::Codex,
                &CliCodingRequest {
                    model: None,
                    workspace: ws,
                    system_prompt: String::new(),
                    user_prompt: "hang".into(),
                    thinking: ThinkingLevel::Auto,
                    timeout_secs: 1,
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
        assert!(matches!(terr, AiError::Timeout { .. }));
        assert!(start.elapsed() < Duration::from_millis(2200));

        // Orca select rejects antigravity + system and shell injection
        let bridge = OrcaAccountBridge::default();
        assert!(bridge.select_account(CliAgentKind::Agy, "system").is_err());
        assert!(bridge.select_account(CliAgentKind::Claude, "a;id").is_err());
        assert!(bridge.select_account(CliAgentKind::Jeo, "acct").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_chat_capable_adapter_has_read_only_flag_and_opencode_fails_closed() {
        let req = ChatRequest {
            bot_slug: "b".into(),
            user_prompt: "-dash-prompt".into(),
            model: None,
            ..Default::default()
        };
        for kind in CliAgentKind::ALL {
            let adapter = adapter_for(kind);
            if kind == CliAgentKind::OpenCode {
                assert!(
                    adapter.build_chat_argv(&req, None, None).is_none(),
                    "opencode must not expose chat argv"
                );
                let err = adapter.chat("missing-opencode", &req).unwrap_err();
                assert!(
                    err.to_string().contains("read-only"),
                    "unexpected opencode chat err: {err}"
                );
                continue;
            }
            let argv = adapter
                .build_chat_argv(&req, None, None)
                .unwrap_or_else(|| panic!("expected chat argv for {kind}"));
            let joined = argv.join(" ");
            match kind {
                CliAgentKind::Agy => {
                    assert!(joined.contains("--mode plan") && joined.contains("--sandbox"));
                    assert!(argv.last().is_some_and(|a| a.starts_with("-p=")));
                }
                CliAgentKind::Claude => {
                    assert!(
                        joined.contains("--permission-mode dontAsk") && joined.contains("--tools"),
                        "unexpected claude chat argv: {argv:?}"
                    );
                }
                CliAgentKind::Codex => assert!(joined.contains("--sandbox read-only")),
                CliAgentKind::Jeo => assert_eq!(argv.first().map(String::as_str), Some("chat")),
                CliAgentKind::Gemini => assert!(joined.contains("--approval-mode plan")),
                CliAgentKind::Pi => assert!(joined.contains("--no-tools")),
                CliAgentKind::OpenCode => unreachable!(),
                other => {
                    assert!(
                        other.is_acp() && !argv.is_empty(),
                        "expected non-empty ACP argv for {other}"
                    );
                }
            }
        }
    }

    #[test]
    fn parses_opencode_and_pi_ndjson_and_warns_on_exit_zero_unparsed() {
        let oc_ndjson = concat!(
            r#"{"type":"step_start","sessionID":"s1"}"#,
            "\n",
            r#"{"type":"text","model":"open/m1","part":{"text":"Hello "}}"#,
            "\n",
            r#"{"type":"text","part":{"text":"OpenCode"}}"#,
            "\n",
            r#"{"type":"step_finish","reason":"stop"}"#,
        );
        let (oc_text, oc_model) = parse_opencode_ndjson(oc_ndjson).unwrap();
        assert_eq!(oc_text, "Hello OpenCode");
        assert_eq!(oc_model.as_deref(), Some("open/m1"));

        let pi_ndjson = concat!(
            r#"{"type":"session","version":3,"id":"abc"}"#,
            "\n",
            r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hi "}}"#,
            "\n",
            r#"{"type":"message_end","message":{"role":"assistant","model":"pi-m","content":[{"type":"text","text":"Hi Pi"}]}}"#,
        );
        let (pi_text, pi_model) = parse_pi_ndjson(pi_ndjson).unwrap();
        assert_eq!(pi_text, "Hi Pi");
        assert_eq!(pi_model.as_deref(), Some("pi-m"));

        // L5: "not set" MUST NOT be parsed as logged in for jeo auth status text fallback.
        let (li, _dm, rp, _acct) = parse_jeo_auth_status_text(
            "Provider\nopenai  not set\nanthropic  unset\nDefault model: openai/gpt-5.4\n",
        );
        assert!(!li);
        assert!(rp.is_empty());
        let (li2, _dm2, rp2, _acct2) =
            parse_jeo_auth_status_text("Provider\nanthropic  set  <alice@example.test>\n");
        assert!(li2);
        assert_eq!(rp2, vec!["anthropic"]);

        // Exit-0 unparsed coding output returns distinct warning.
        let err = unparsed_exit_zero_err("opencode-cli");
        assert!(
            err.to_string().contains("exited 0")
                && err.to_string().contains("workspace may have been modified")
        );
    }

    #[cfg(unix)]
    #[test]
    fn jeo_probe_marks_default_model_unavailable_when_provider_not_ready() {
        let dir = make_stub_dir("jeo-l5");
        let jeo_bin = write_exec(
            &dir,
            "jeo",
            r#"case "${1:-}" in
  --version) echo "jeo v1.0.30";;
  status) echo '{"version":"1.0.30","defaultModel":"openai/gpt-5.4","providers":[{"name":"anthropic","ready":true,"authKind":"oauth","loggedIn":true}]}';;
  provider) echo "No custom providers registered.";;
esac"#,
        );
        let probe = JeoAdapter.probe(&jeo_bin, None);
        assert!(probe.cli_session_logged_in);
        let dm = probe
            .models
            .iter()
            .find(|m| m.id == "openai/gpt-5.4")
            .unwrap();
        assert!(
            !dm.available,
            "openai defaultModel must not be available when only anthropic is ready"
        );
        let ant = probe
            .models
            .iter()
            .find(|m| m.id == "anthropic/claude-sonnet-4-6")
            .unwrap();
        assert!(ant.available);
        assert_eq!(
            probe.default_model.as_deref(),
            Some("anthropic/claude-sonnet-4-6")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn agy_usage_error_exit_2_is_marked_retryable() {
        let dir = make_stub_dir("agy-exit2");
        let agy_bad = write_exec(
            &dir,
            "agy",
            r#"echo 'error: -p took "--output-format" as its prompt' >&2; exit 2"#,
        );
        let mgr = AgentLoginManager::new(
            AgentBinaryOverrides::default().with_bin(CliAgentKind::Agy, &agy_bad),
        );
        let err = mgr
            .execute_chat(
                CliAgentKind::Agy,
                &ChatRequest {
                    bot_slug: "b".into(),
                    user_prompt: "hi".into(),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(
                err,
                AiError::Cli {
                    retryable: true,
                    ..
                }
            ),
            "expected retryable exit-2 error, got {err:?}"
        );
        // L-a: In coding mode, generic exit 2 or "Token usage:" MUST NOT be marked retryable.
        let codex_partial = write_exec(
            &dir,
            "agy-partial",
            r#"echo 'Token usage: 1200 tokens' >&2; exit 2"#,
        );
        let mgr_partial = AgentLoginManager::new(
            AgentBinaryOverrides::default().with_bin(CliAgentKind::Agy, &codex_partial),
        );
        let coding_err = mgr_partial
            .execute_coding(
                CliAgentKind::Agy,
                &CliCodingRequest {
                    model: None,
                    workspace: dir.clone(),
                    system_prompt: String::new(),
                    user_prompt: "edit".into(),
                    thinking: ThinkingLevel::High,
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
            matches!(
                coding_err,
                AiError::Cli {
                    retryable: false,
                    ..
                }
            ),
            "expected non-retryable coding exit-2 error, got {coding_err:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn agy_fallback_discovers_home_gemini_bin_when_path_is_minimal() {
        let base = make_stub_dir("agy-fallback-found");
        let home = base.join("home");
        let gemini_bin_dir = home.join(".gemini").join("bin");
        fs::create_dir_all(&gemini_bin_dir).unwrap();
        let mock_agy = write_exec(
            &gemini_bin_dir,
            "agy",
            r#"case "${1:-}" in
  --version) echo "1.6.4";;
  login) echo "Signed in (Google OAuth).";;
  models) printf 'gemini-4-neon-high  Gemini Neon (High)\n';;
esac"#,
        );

        let minimal_path = std::ffi::OsStr::new("/usr/bin:/bin");
        let found = find_cli_agent_binary_in(
            CliAgentKind::Agy,
            None,
            Some(minimal_path),
            Some(&home),
            &[],
        );
        assert_eq!(found.as_deref(), Some(Path::new(&mock_agy)));

        // Empty and unset PATH still discover $HOME/.gemini/bin/agy.
        assert_eq!(
            find_cli_agent_binary_in(
                CliAgentKind::Agy,
                None,
                Some(std::ffi::OsStr::new("")),
                Some(&home),
                &[]
            )
            .as_deref(),
            Some(Path::new(&mock_agy))
        );
        assert_eq!(
            find_cli_agent_binary_in(CliAgentKind::Agy, None, None, Some(&home), &[]).as_deref(),
            Some(Path::new(&mock_agy))
        );

        // Discovered binary probes cleanly as installed and logged in.
        let resolved = resolve_cli_agent_binary_in(
            CliAgentKind::Agy,
            None,
            Some(minimal_path),
            Some(&home),
            &[],
        );
        let probe = AgyAdapter.probe(&resolved, None);
        assert!(probe.installed);
        assert!(probe.cli_session_logged_in);
        assert_eq!(probe.version.as_deref(), Some("1.6.4"));

        // PATH takes precedence over $HOME/.gemini/bin.
        let path_dir = base.join("path-bin");
        fs::create_dir_all(&path_dir).unwrap();
        let path_agy = write_exec(&path_dir, "agy", "echo 9.9.9");
        assert_eq!(
            find_cli_agent_binary_in(
                CliAgentKind::Agy,
                None,
                Some(path_dir.as_os_str()),
                Some(&home),
                &[]
            )
            .as_deref(),
            Some(Path::new(&path_agy))
        );

        // Explicit override wins and must NOT fall back to $HOME/.gemini/bin.
        let explicit_missing = base.join("explicit-missing-agy");
        let explicit_s = explicit_missing.to_string_lossy();
        assert_eq!(
            find_cli_agent_binary_in(
                CliAgentKind::Agy,
                Some(&explicit_s),
                Some(minimal_path),
                Some(&home),
                &[]
            )
            .as_deref(),
            Some(explicit_missing.as_path())
        );

        // Non-executable file in $HOME/.gemini/bin/agy is ignored.
        let non_exec_home = base.join("non-exec-home");
        let non_exec_dir = non_exec_home.join(".gemini").join("bin");
        fs::create_dir_all(&non_exec_dir).unwrap();
        let non_exec_agy = non_exec_dir.join("agy");
        fs::write(&non_exec_agy, "#!/bin/sh\necho 1.0.0\n").unwrap();
        fs::set_permissions(&non_exec_agy, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(find_cli_agent_binary_in(
            CliAgentKind::Agy,
            None,
            Some(std::ffi::OsStr::new("")),
            Some(&non_exec_home),
            &[]
        )
        .is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn agy_fallback_reports_not_installed_when_absent_from_path_and_home() {
        let base = make_stub_dir("agy-fallback-missing");
        let empty_home = base.join("empty-home");
        fs::create_dir_all(&empty_home).unwrap();

        let found = find_cli_agent_binary_in(
            CliAgentKind::Agy,
            None,
            Some(std::ffi::OsStr::new("")),
            Some(&empty_home),
            &[],
        );
        assert!(found.is_none());

        let missing = empty_home.join("missing-agy");
        let st = AgentLoginManager::new(
            AgentBinaryOverrides::default()
                .with_bin(CliAgentKind::Agy, missing.to_string_lossy())
                .with_orca_bin(empty_home.join("missing-orca").to_string_lossy()),
        )
        .probe_single(CliAgentKind::Agy, None);
        assert!(!st.installed);
        assert!(!st.logged_in);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn agy_effort_omitted_when_model_has_effort_suffix_and_kept_for_base_model() {
        let req_base = ChatRequest {
            bot_slug: "b".into(),
            user_prompt: "hi".into(),
            ..Default::default()
        };
        let ws = Path::new("/tmp/ws");

        for thinking in [
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
            ThinkingLevel::Auto,
            ThinkingLevel::Max,
            ThinkingLevel::Off,
        ] {
            let mut req = req_base.clone();
            req.thinking = Some(thinking);
            let chat_argv = AgyAdapter
                .build_chat_argv(&req, Some("gemini-4-neon-high"), None)
                .unwrap();
            assert!(
                !chat_argv.iter().any(|a| a == "--effort"),
                "chat emitted --effort for suffixed model with {thinking:?}: {chat_argv:?}"
            );
            assert!(chat_argv
                .windows(2)
                .any(|w| w == ["--model", "gemini-4-neon-high"]));

            let (code_argv, _) = AgyAdapter.build_coding_argv(
                Some("gemini-4-neon-high"),
                ws,
                "fix",
                thinking,
                None,
                None,
            );
            assert!(
                !code_argv.iter().any(|a| a == "--effort"),
                "coding emitted --effort for suffixed model with {thinking:?}: {code_argv:?}"
            );
            assert!(code_argv
                .windows(2)
                .any(|w| w == ["--model", "gemini-4-neon-high"]));
        }

        for suffixed in [
            "model-none",
            "model-LOW",
            "model-Medium",
            "model-high",
            "Gemini-4-Neon-XHIGH",
            "model-Max",
        ] {
            let mut req = req_base.clone();
            req.thinking = Some(ThinkingLevel::Low);
            let chat_argv = AgyAdapter
                .build_chat_argv(&req, Some(suffixed), None)
                .unwrap();
            assert!(
                !chat_argv.iter().any(|a| a == "--effort"),
                "chat emitted --effort for {suffixed}: {chat_argv:?}"
            );
            let (code_argv, _) = AgyAdapter.build_coding_argv(
                Some(suffixed),
                ws,
                "fix",
                ThinkingLevel::High,
                None,
                None,
            );
            assert!(
                !code_argv.iter().any(|a| a == "--effort"),
                "coding emitted --effort for {suffixed}: {code_argv:?}"
            );
        }

        for model_opt in [Some("gemini-4-neon"), None] {
            for (thinking, expected_effort) in [
                (ThinkingLevel::Low, Some("low")),
                (ThinkingLevel::Medium, Some("medium")),
                (ThinkingLevel::High, Some("high")),
                (ThinkingLevel::Max, Some("max")),
                (ThinkingLevel::Off, Some("none")),
                (ThinkingLevel::Auto, None),
            ] {
                let mut req = req_base.clone();
                req.thinking = Some(thinking);
                let chat_argv = AgyAdapter.build_chat_argv(&req, model_opt, None).unwrap();
                let (code_argv, _) =
                    AgyAdapter.build_coding_argv(model_opt, ws, "fix", thinking, None, None);
                match expected_effort {
                    Some(eff) => {
                        assert!(
                            chat_argv.windows(2).any(|w| w == ["--effort", eff]),
                            "expected chat --effort {eff} for {model_opt:?}/{thinking:?}: {chat_argv:?}"
                        );
                        assert!(
                            code_argv.windows(2).any(|w| w == ["--effort", eff]),
                            "expected coding --effort {eff} for {model_opt:?}/{thinking:?}: {code_argv:?}"
                        );
                    }
                    None => {
                        assert!(!chat_argv.iter().any(|a| a == "--effort"));
                        assert!(!code_argv.iter().any(|a| a == "--effort"));
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn cli_binary_lookup_ignores_relative_path_and_relative_home() {
        let base = make_stub_dir("rel-lookup");
        let rel_path_abs = base.join("rel-path");
        let rel_home_abs = base.join("rel-home");
        let rel_home_gemini = rel_home_abs.join(".gemini").join("bin");
        fs::create_dir_all(&rel_path_abs).unwrap();
        fs::create_dir_all(&rel_home_gemini).unwrap();
        let path_bin = write_exec(&rel_path_abs, "agy", "echo 1.0.0");
        let home_bin = write_exec(&rel_home_gemini, "agy", "echo 1.0.0");

        let cwd = std::env::current_dir().unwrap();
        let depth = cwd
            .components()
            .filter(|c| matches!(c, std::path::Component::Normal(_)))
            .count();
        let to_rel = |abs: &Path| -> PathBuf {
            let mut p = PathBuf::new();
            for _ in 0..depth {
                p.push("..");
            }
            for comp in abs.components() {
                if let std::path::Component::Normal(seg) = comp {
                    p.push(seg);
                }
            }
            p
        };
        let rel_path = to_rel(&rel_path_abs);
        let rel_home = to_rel(&rel_home_abs);
        assert!(!rel_path.is_absolute() && rel_path.exists());
        assert!(!rel_home.is_absolute() && rel_home.exists());

        assert!(find_cli_agent_binary_in(
            CliAgentKind::Agy,
            None,
            Some(rel_path.as_os_str()),
            Some(&rel_home),
            &[],
        )
        .is_none());

        assert_eq!(
            find_cli_agent_binary_in(
                CliAgentKind::Agy,
                None,
                Some(rel_path_abs.as_os_str()),
                None,
                &[],
            )
            .as_deref(),
            Some(Path::new(&path_bin))
        );
        assert_eq!(
            find_cli_agent_binary_in(
                CliAgentKind::Agy,
                None,
                Some(std::ffi::OsStr::new("")),
                Some(&rel_home_abs),
                &[],
            )
            .as_deref(),
            Some(Path::new(&home_bin))
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn fallback_dir_appended_to_child_path_for_env_shebang_scripts() {
        let base = make_stub_dir("env-shebang-fallback");
        let home = base.join("home");
        let bun_bin = home.join(".bun").join("bin");
        fs::create_dir_all(&bun_bin).unwrap();
        let _interp = write_exec(&bun_bin, "mock-bun-interp", r#"exec /bin/sh "$@""#);
        let codex_path = bun_bin.join("codex");
        fs::write(
            &codex_path,
            "#!/usr/bin/env mock-bun-interp\necho 'codex-cli 0.99.0'\n",
        )
        .unwrap();
        fs::set_permissions(&codex_path, fs::Permissions::from_mode(0o755)).unwrap();

        let resolved = resolve_cli_agent_binary_in(
            CliAgentKind::Codex,
            None,
            Some(std::ffi::OsStr::new("/usr/bin:/bin")),
            Some(&home),
            &[],
        );
        assert_eq!(resolved, codex_path.to_string_lossy());

        let mut minimal_env = BTreeMap::new();
        minimal_env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
        let with_dir = env_with_bin_dir_in_path(&resolved, &minimal_env);
        let dirs: Vec<PathBuf> = std::env::split_paths(with_dir.get("PATH").unwrap()).collect();
        assert_eq!(dirs.last().map(PathBuf::as_path), Some(bun_bin.as_path()));
        let deduped = env_with_bin_dir_in_path(&resolved, &with_dir);
        assert_eq!(deduped.get("PATH"), with_dir.get("PATH"));

        let out = run_cli_bounded(
            "codex-cli",
            &resolved,
            &["--version".to_string()],
            &minimal_env,
            None,
            None,
            5,
        )
        .expect("env-shebang script should succeed via appended fallback dir in PATH");
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("codex-cli 0.99.0"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn wave2_s_h3_claude_codex_never_run_bare_models_and_reject_prose_tokens() {
        let dir = make_stub_dir("s-h3-no-models");
        let claude_log = dir.join("claude.log");
        let claude_bin = write_exec(
            &dir,
            "claude",
            &format!(
                "echo \"$*\" >> '{}'\nif [ \"$1\" = \"--version\" ]; then echo '2.0.0'; exit 0; fi\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then echo '{{\"loggedIn\":true,\"authMethod\":\"oauth\"}}'; exit 0; fi\nexit 0",
                claude_log.display()
            ),
        );
        let codex_log = dir.join("codex.log");
        let codex_bin = write_exec(
            &dir,
            "codex",
            &format!(
                "echo \"$*\" >> '{}'\nif [ \"$1\" = \"--version\" ]; then echo '0.9.0'; exit 0; fi\nif [ \"$1\" = \"login\" ] && [ \"$2\" = \"status\" ]; then echo 'Logged in using ChatGPT'; exit 0; fi\nexit 0",
                codex_log.display()
            ),
        );
        let prof = dir.join("profile");
        fs::create_dir_all(&prof).unwrap();
        fs::write(prof.join("settings.json"), r#"{"model":"claude-opus-5-6"}"#).unwrap();
        fs::write(prof.join("config.toml"), "model = \"gpt-5.3-codex\"\n").unwrap();

        let cp = ClaudeAdapter.probe_with_profile(&claude_bin, None, Some(&prof));
        assert!(cp.cli_session_logged_in);
        assert!(cp.models.iter().any(|m| m.id == "claude-opus-5-6"));
        let c_args = fs::read_to_string(&claude_log).unwrap_or_default();
        assert!(
            !c_args.lines().any(|l| l.trim() == "models"),
            "claude probe executed bare models prompt: {c_args}"
        );

        let xp = CodexAdapter.probe_with_profile(&codex_bin, None, Some(&prof));
        assert!(xp.cli_session_logged_in);
        assert!(xp.models.iter().any(|m| m.id == "gpt-5.3-codex"));
        let x_args = fs::read_to_string(&codex_log).unwrap_or_default();
        assert!(
            !x_args.lines().any(|l| l.trim() == "models"),
            "codex probe executed bare models prompt: {x_args}"
        );

        let parsed = parse_discovered_models_output(
            CliAgentKind::Grok,
            "well-known configuration error\nNot logged in\nPlease sign-in first\ngrok-4 Grok 4\nclaude-opus-5-6\n",
            true,
            vec![AgentRole::Chat],
        );
        let ids: Vec<&str> = parsed.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["grok-4", "claude-opus-5-6"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_resume_places_exec_flags_before_resume_and_preserves_sandbox() {
        let req = ChatRequest {
            user_prompt: "turn 2".to_string(),
            model: Some("gpt-5-codex".to_string()),
            thinking: Some(ThinkingLevel::Medium),
            persistent_session: true,
            resume_session_id: Some("tid-123".to_string()),
            ..Default::default()
        };
        let chat_args = CodexAdapter
            .build_chat_argv(&req, Some("gpt-5-codex"), None)
            .unwrap();
        let res_pos = chat_args.iter().position(|a| a == "resume").unwrap();
        let sb_pos = chat_args.iter().position(|a| a == "--sandbox").unwrap();
        let col_pos = chat_args.iter().position(|a| a == "--color").unwrap();
        assert!(sb_pos < res_pos && col_pos < res_pos, "{chat_args:?}");
        assert_eq!(chat_args[sb_pos + 1], "read-only");
        assert!(!chat_args[res_pos..]
            .iter()
            .any(|a| a == "--color" || a == "-C" || a == "--sandbox"));
        assert!(!chat_args.iter().any(|a| a == "--ephemeral"));
    }
}
