//! Sanctioned read-only & account-selection bridge for the official `orca account` CLI.
//!
//! Security invariants:
//! - Never reads Orca's private internal storage, tokens, keychains, or profile directories.
//! - Explicitly ignores any `home` filesystem path returned by `orca account list --json`.
//! - Spawns `orca` directly via `Command::new` with a scrubbed OS-only environment.
//! - Degrades gracefully when `orca` is absent or the Orca runtime is stopped.

use crate::{parse_first_json_object, run_cli_bounded, AiError};
use jeo_bot_policy::{
    build_bot_child_env, redact_secrets, strip_ansi_bidi_and_controls,
    validate_orca_account_selector,
};
use jeo_bot_types::{CliAgentKind, OrcaAccountSummary};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const DEFAULT_ORCA_BIN: &str = "orca";
pub const ORCA_PROBE_TIMEOUT_SECS: u64 = 4;
const ORCA_SELECT_TIMEOUT_SECS: u64 = 8;

const ORCA_ALLOWED_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SYSTEMROOT",
    "COMSPEC",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TERM",
    "TERMINFO",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TZ",
    "NO_COLOR",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaProviderAccounts {
    pub accounts: Vec<OrcaAccountSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_label: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaBridgeSnapshot {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub by_agent: BTreeMap<CliAgentKind, OrcaProviderAccounts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaSelectResult {
    pub agent: CliAgentKind,
    pub orca_agent_id: String,
    pub selector: String,
    pub ok: bool,
    pub applies_to_direct_cli: bool,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_account: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaWorktreeSummary {
    pub id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub is_main: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaBotSummary {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaBrowserTabSummary {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaAgentSessionSummary {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaReferenceSummary {
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaWorkspaceSurfaces {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub worktrees: Vec<OrcaWorktreeSummary>,
    #[serde(default)]
    pub bots: Vec<OrcaBotSummary>,
    #[serde(default)]
    pub browser_tabs: Vec<OrcaBrowserTabSummary>,
    #[serde(default)]
    pub agent_sessions: Vec<OrcaAgentSessionSummary>,
    #[serde(default)]
    pub references: Vec<OrcaReferenceSummary>,
}

#[derive(Debug, Clone)]
pub struct OrcaAccountBridge {
    bin: String,
}

impl Default for OrcaAccountBridge {
    fn default() -> Self {
        Self::new(DEFAULT_ORCA_BIN)
    }
}

impl OrcaAccountBridge {
    pub fn new(bin: impl Into<String>) -> Self {
        Self { bin: bin.into() }
    }

    pub fn bin(&self) -> &str {
        &self.bin
    }

    pub fn list_accounts(&self) -> OrcaBridgeSnapshot {
        let env = build_orca_env();
        let args = vec![
            "account".to_string(),
            "list".to_string(),
            "--json".to_string(),
        ];
        let output = match run_cli_bounded(
            "orca",
            &self.bin,
            &args,
            &env,
            None,
            None,
            ORCA_PROBE_TIMEOUT_SECS,
        ) {
            Ok(out) => out,
            Err(err) => {
                return OrcaBridgeSnapshot {
                    available: false,
                    error: Some(sanitize_cli_text(&err.to_string())),
                    by_agent: BTreeMap::new(),
                };
            }
        };
        if !output.status.success() || output.stdout_truncated {
            let raw_err = String::from_utf8_lossy(&output.stderr);
            let fallback = String::from_utf8_lossy(&output.stdout);
            let msg = if !raw_err.trim().is_empty() {
                raw_err.trim()
            } else if !fallback.trim().is_empty() {
                fallback.trim()
            } else {
                "orca account list failed (runtime may be stopped)"
            };
            return OrcaBridgeSnapshot {
                available: false,
                error: Some(sanitize_cli_text(msg)),
                by_agent: BTreeMap::new(),
            };
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_orca_account_list_json(&stdout)
    }

    pub fn select_account(
        &self,
        agent: CliAgentKind,
        selector: &str,
    ) -> Result<OrcaSelectResult, AiError> {
        let clean_sel = validate_orca_account_selector(selector).map_err(|e| AiError::Cli {
            provider: "orca",
            message: e.to_string(),
            retryable: false,
        })?;
        let orca_id = agent.orca_agent_id().ok_or_else(|| AiError::Cli {
            provider: "orca",
            message: format!(
                "agent '{}' is not managed by `orca account select` (supported: agy, claude, codex, opencode)",
                agent.as_str()
            ),
            retryable: false,
        })?;
        if agent == CliAgentKind::Agy && clean_sel.eq_ignore_ascii_case("system") {
            return Err(AiError::Cli {
                provider: "orca",
                message: "Orca Antigravity accounts do not have a 'system' default; pass an account id or email from `jbs auth status`".to_string(),
                retryable: false,
            });
        }
        let env = build_orca_env();
        let args = vec![
            "account".to_string(),
            "select".to_string(),
            "--agent".to_string(),
            orca_id.to_string(),
            "--account".to_string(),
            clean_sel.clone(),
            "--json".to_string(),
        ];
        let output = run_cli_bounded(
            "orca",
            &self.bin,
            &args,
            &env,
            None,
            None,
            ORCA_SELECT_TIMEOUT_SECS,
        )?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let detail = if !stderr.trim().is_empty() {
                stderr.trim()
            } else if !stdout.trim().is_empty() {
                stdout.trim()
            } else {
                "orca account select exited with non-zero status"
            };
            return Err(AiError::Cli {
                provider: "orca",
                message: sanitize_cli_text(detail),
                retryable: false,
            });
        }
        let parsed = parse_first_json_object(stdout.trim());
        if let Some(ref val) = parsed {
            if val.get("ok").and_then(Value::as_bool) == Some(false) {
                let err_msg = val
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("orca account select reported failure");
                return Err(AiError::Cli {
                    provider: "orca",
                    message: sanitize_cli_text(err_msg),
                    retryable: false,
                });
            }
        }
        let active_account = Some(clean_sel.clone());
        let note = format!(
            "Selected '{orca_id}' account in Orca for new Orca-launched sessions. Direct CLI execution by JeoBts uses each CLI's own login session (run `{}` if direct CLI status is signed out).",
            agent.login_hint()
        );
        Ok(OrcaSelectResult {
            agent,
            orca_agent_id: orca_id.to_string(),
            selector: clean_sel,
            ok: true,
            applies_to_direct_cli: false,
            note,
            active_account,
        })
    }

    pub fn add_account_interactive(&self, agent: CliAgentKind) -> Result<i32, AiError> {
        self.add_account_interactive_with_stdio(agent, false)
    }

    pub fn add_account_interactive_with_stdio(
        &self,
        agent: CliAgentKind,
        stdout_to_stderr: bool,
    ) -> Result<i32, AiError> {
        if agent == CliAgentKind::Agy {
            return Err(AiError::Cli {
                provider: "orca",
                message: "Orca does not support `orca account add --agent antigravity`; run `jbs auth login agy` (official `agy login`) and save it in Orca Settings > AI Provider Accounts".to_string(),
                retryable: false,
            });
        }
        let orca_id = agent.orca_agent_id().ok_or_else(|| AiError::Cli {
            provider: "orca",
            message: format!(
                "agent '{}' does not support `orca account add` (supported: claude, codex, opencode)",
                agent.as_str()
            ),
            retryable: false,
        })?;
        let env = build_orca_env();
        let stdout_cfg = if stdout_to_stderr {
            std::process::Stdio::from(std::io::stderr())
        } else {
            std::process::Stdio::inherit()
        };
        let status = std::process::Command::new(&self.bin)
            .args(["account", "add", "--agent", orca_id])
            .env_clear()
            .envs(&env)
            .stdin(std::process::Stdio::inherit())
            .stdout(stdout_cfg)
            .stderr(std::process::Stdio::inherit())
            .status()
            .map_err(|e| AiError::Cli {
                provider: "orca",
                message: format!("failed to spawn '{}': {e}", self.bin),
                retryable: false,
            })?;
        Ok(status.code().unwrap_or(1))
    }

    /// List Orca-managed worktrees (read-only; strips `home` and absolute paths).
    pub fn list_worktrees(&self) -> Result<Vec<OrcaWorktreeSummary>, AiError> {
        let stdout = self.run_readonly_json(&["worktree", "list", "--json"], "worktree list")?;
        parse_orca_worktrees_json(&stdout).map_err(|msg| AiError::Cli {
            provider: "orca",
            message: msg,
            retryable: false,
        })
    }

    /// List reachable Orca bots (read-only; strips `home`, tokens, cookies, credentials).
    pub fn list_bots(&self) -> Result<Vec<OrcaBotSummary>, AiError> {
        let stdout = self.run_readonly_json(&["bot", "list", "--json"], "bot list")?;
        parse_orca_bots_json(&stdout).map_err(|msg| AiError::Cli {
            provider: "orca",
            message: msg,
            retryable: false,
        })
    }

    /// List open browser tabs across worktrees (read-only; HTTPS/HTTP only, strips query/credentials).
    pub fn list_browser_tabs(&self) -> Result<Vec<OrcaBrowserTabSummary>, AiError> {
        let stdout = self.run_readonly_json(
            &["browser", "tab", "list", "--worktree", "all", "--json"],
            "browser tab list",
        )?;
        parse_orca_browser_tabs_json(&stdout).map_err(|msg| AiError::Cli {
            provider: "orca",
            message: msg,
            retryable: false,
        })
    }

    /// List Orca agent sessions (read-only; strips `home`, tokens, and raw paths).
    pub fn list_agent_sessions(&self) -> Result<Vec<OrcaAgentSessionSummary>, AiError> {
        let stdout = self.run_readonly_json(&["agent", "list", "--json"], "agent list")?;
        parse_orca_agent_sessions_json(&stdout).map_err(|msg| AiError::Cli {
            provider: "orca",
            message: msg,
            retryable: false,
        })
    }

    /// List linked reviews/issues for a validated worktree selector (read-only; HTTPS URLs only).
    pub fn list_references(
        &self,
        worktree_selector: &str,
    ) -> Result<Vec<OrcaReferenceSummary>, AiError> {
        let clean_sel = validate_orca_worktree_selector(worktree_selector)?;
        let stdout = self.run_readonly_json(
            &["reference", "list", "--worktree", &clean_sel, "--json"],
            "reference list",
        )?;
        parse_orca_references_json(&stdout).map_err(|msg| AiError::Cli {
            provider: "orca",
            message: msg,
            retryable: false,
        })
    }

    /// Probe all read-only Orca workspace surfaces and degrade gracefully on error.
    pub fn probe_workspace_surfaces(&self) -> OrcaWorkspaceSurfaces {
        let worktrees_res = self.list_worktrees();
        if let Err(AiError::NotInstalled { ref message, .. }) = worktrees_res {
            return OrcaWorkspaceSurfaces {
                available: false,
                error: Some(sanitize_cli_text(message)),
                ..Default::default()
            };
        }

        let bots_res = self.list_bots();
        let tabs_res = self.list_browser_tabs();
        let sessions_res = self.list_agent_sessions();
        let refs_res = self.list_references("active");

        let any_ok = worktrees_res.is_ok()
            || bots_res.is_ok()
            || tabs_res.is_ok()
            || sessions_res.is_ok()
            || refs_res.is_ok();

        if !any_ok {
            let first_err = worktrees_res
                .err()
                .or_else(|| bots_res.err())
                .or_else(|| tabs_res.err())
                .or_else(|| sessions_res.err())
                .or_else(|| refs_res.err())
                .map(|e| sanitize_cli_text(&e.to_string()));
            return OrcaWorkspaceSurfaces {
                available: false,
                error: first_err,
                ..Default::default()
            };
        }

        OrcaWorkspaceSurfaces {
            available: true,
            error: None,
            worktrees: worktrees_res.unwrap_or_default(),
            bots: bots_res.unwrap_or_default(),
            browser_tabs: tabs_res.unwrap_or_default(),
            agent_sessions: sessions_res.unwrap_or_default(),
            references: refs_res.unwrap_or_default(),
        }
    }

    fn run_readonly_json(&self, args: &[&str], label: &str) -> Result<String, AiError> {
        let env = build_orca_env();
        let owned_args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let output = run_cli_bounded(
            "orca",
            &self.bin,
            &owned_args,
            &env,
            None,
            None,
            ORCA_PROBE_TIMEOUT_SECS,
        )?;
        if !output.status.success() || output.stdout_truncated {
            let raw_err = String::from_utf8_lossy(&output.stderr);
            let fallback = String::from_utf8_lossy(&output.stdout);
            let msg = if !raw_err.trim().is_empty() {
                raw_err.trim().to_string()
            } else if !fallback.trim().is_empty() {
                fallback.trim().to_string()
            } else if output.stdout_truncated {
                format!("orca {label} output exceeded size limit")
            } else {
                format!("orca {label} failed (runtime may be stopped)")
            };
            return Err(AiError::Cli {
                provider: "orca",
                message: sanitize_cli_text(&msg),
                retryable: false,
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

pub fn build_orca_env() -> BTreeMap<String, String> {
    let base: BTreeMap<String, String> = std::env::vars().collect();
    let filtered = build_bot_child_env(&base, &BTreeMap::new());
    filtered
        .into_iter()
        .filter(|(k, _)| {
            ORCA_ALLOWED_ENV_KEYS.contains(&k.as_str())
                || k.starts_with("LC_")
                || k.starts_with("XDG_")
        })
        .collect()
}

fn sanitize_cli_text(raw: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(raw);
    redact_secrets(&stripped).text.trim().to_string()
}

pub fn parse_orca_account_list_json(raw: &str) -> OrcaBridgeSnapshot {
    let Some(val) = parse_first_json_object(raw.trim()) else {
        return OrcaBridgeSnapshot {
            available: false,
            error: Some("invalid JSON output from `orca account list --json`".to_string()),
            by_agent: BTreeMap::new(),
        };
    };
    if val.get("ok").and_then(Value::as_bool) == Some(false) {
        let err = val
            .get("error")
            .and_then(Value::as_str)
            .map(sanitize_cli_text)
            .unwrap_or_else(|| "orca runtime reported error".to_string());
        return OrcaBridgeSnapshot {
            available: false,
            error: Some(err),
            by_agent: BTreeMap::new(),
        };
    }
    let root = val.get("result").unwrap_or(&val);
    let mut by_agent = BTreeMap::new();
    for (agent, key) in [
        (CliAgentKind::Agy, "antigravity"),
        (CliAgentKind::Claude, "claude"),
        (CliAgentKind::Codex, "codex"),
        (CliAgentKind::OpenCode, "opencode"),
    ] {
        let Some(section) = root.get(key) else {
            continue;
        };
        let parsed = parse_orca_provider_section(section);
        by_agent.insert(agent, parsed);
    }
    OrcaBridgeSnapshot {
        available: true,
        error: None,
        by_agent,
    }
}

fn parse_orca_provider_section(section: &Value) -> OrcaProviderAccounts {
    let active_id = section
        .get("activeAccountId")
        .and_then(Value::as_str)
        .map(sanitize_cli_text)
        .filter(|s| !s.is_empty());
    let selected_id = section
        .get("selectedAccountId")
        .and_then(Value::as_str)
        .map(sanitize_cli_text)
        .filter(|s| !s.is_empty());
    let mut accounts = Vec::new();
    let mut active_label = None;

    if let Some(arr) = section.get("accounts").and_then(Value::as_array) {
        for item in arr {
            let Some(id_raw) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let id = sanitize_cli_text(id_raw);
            if id.is_empty() {
                continue;
            }
            // Intentionally ignore `home` and any credential/token fields.
            let email = item
                .get("email")
                .and_then(Value::as_str)
                .map(sanitize_cli_text)
                .filter(|s| !s.is_empty());
            let label = item
                .get("workspaceLabel")
                .or_else(|| item.get("label"))
                .or_else(|| item.get("organizationName"))
                .and_then(Value::as_str)
                .map(sanitize_cli_text)
                .filter(|s| !s.is_empty());
            let auth_method = item
                .get("authMethod")
                .and_then(Value::as_str)
                .map(sanitize_cli_text)
                .filter(|s| !s.is_empty());
            let active = active_id.as_deref() == Some(id.as_str());
            let selected = selected_id.as_deref() == Some(id.as_str()) || active;
            if active && active_label.is_none() {
                active_label = email
                    .clone()
                    .or_else(|| label.clone())
                    .or_else(|| Some(id.clone()));
            }
            accounts.push(OrcaAccountSummary {
                id,
                email,
                label,
                auth_method,
                active,
                selected,
            });
        }
    }

    OrcaProviderAccounts {
        accounts,
        active_account_id: active_id,
        selected_account_id: selected_id,
        active_label,
    }
}

const MAX_ORCA_SELECTOR_LEN: usize = 256;
const MAX_ORCA_URL_LEN: usize = 1024;

/// Validate an Orca worktree selector before passing it to `orca reference list`.
/// Blocks leading `-`, `..`, control characters, and shell metacharacters.
pub fn validate_orca_worktree_selector(selector: &str) -> Result<String, AiError> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Err(AiError::Cli {
            provider: "orca",
            message: "worktree selector must not be empty".to_string(),
            retryable: false,
        });
    }
    if trimmed.len() > MAX_ORCA_SELECTOR_LEN {
        return Err(AiError::Cli {
            provider: "orca",
            message: "worktree selector exceeds maximum length".to_string(),
            retryable: false,
        });
    }
    if trimmed.starts_with('-') {
        return Err(AiError::Cli {
            provider: "orca",
            message: "worktree selector must not start with '-'".to_string(),
            retryable: false,
        });
    }
    if trimmed.contains("..") {
        return Err(AiError::Cli {
            provider: "orca",
            message: "worktree selector must not contain '..'".to_string(),
            retryable: false,
        });
    }
    if trimmed.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                ';' | '|'
                    | '&'
                    | '$'
                    | '`'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '<'
                    | '>'
                    | '\\'
                    | '\''
                    | '"'
                    | '*'
                    | '?'
                    | '['
                    | ']'
                    | '!'
                    | '~'
                    | '#'
            )
    }) {
        return Err(AiError::Cli {
            provider: "orca",
            message: "worktree selector contains forbidden control or shell characters".to_string(),
            retryable: false,
        });
    }
    Ok(trimmed.to_string())
}

/// Sanitize a URL from Orca output:
/// - rejects control characters and non-HTTP(S) schemes (or non-HTTPS when `https_only` is true),
/// - strips userinfo credentials (`user:pass@`), query strings (`?...`), and fragments (`#...`),
/// - redacts any secret-like segments remaining in the path.
fn sanitize_url(raw: &str, https_only: bool) -> Option<String> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ORCA_URL_LEN * 2 {
        return None;
    }
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let allowed = if https_only {
        scheme == "https"
    } else {
        scheme == "https" || scheme == "http"
    };
    if !allowed {
        return None;
    }
    // Drop fragment and query string so tokens/secrets in query params are never retained.
    let without_frag = rest.split('#').next().unwrap_or("");
    let without_query = without_frag.split('?').next().unwrap_or("");
    let (authority_raw, path_raw) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };
    // Strip userinfo credentials (`user:pass@host`) if present.
    let host_port = authority_raw
        .rsplit_once('@')
        .map_or(authority_raw, |(_, h)| h);
    if host_port.is_empty() || host_port.chars().any(char::is_whitespace) {
        return None;
    }
    let cleaned = format!("{scheme}://{host_port}{path_raw}");
    let sanitized = sanitize_cli_text(&cleaned);
    if sanitized.is_empty() || sanitized.len() > MAX_ORCA_URL_LEN {
        return None;
    }
    Some(sanitized)
}

/// Strip raw filesystem directory prefixes from identifiers such as `repo-1::/Users/me/proj`
/// or `/Users/me/proj`, leaving ordinary identifiers unchanged.
fn strip_abs_path_if_needed(raw: &str) -> String {
    let clean = sanitize_cli_text(raw);
    if let Some((prefix, rest)) = clean.split_once("::") {
        if rest.starts_with('/') || (rest.len() >= 3 && rest.as_bytes().get(1) == Some(&b':')) {
            let leaf = rest
                .rsplit(['/', '\\'])
                .find(|seg| !seg.is_empty())
                .unwrap_or("workspace");
            return format!("{prefix}::{leaf}");
        }
        return clean;
    }
    if clean.starts_with('/') {
        return clean
            .rsplit('/')
            .find(|seg| !seg.is_empty())
            .unwrap_or("workspace")
            .to_string();
    }
    clean
}

fn parse_orca_json_envelope(raw: &str, label: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    let val = if trimmed.starts_with('[') {
        serde_json::from_str::<Value>(trimmed).ok()
    } else {
        parse_first_json_object(trimmed)
    }
    .ok_or_else(|| format!("invalid JSON output from `orca {label} --json`"))?;

    if val.get("ok").and_then(Value::as_bool) == Some(false) {
        let err = val
            .get("error")
            .and_then(Value::as_str)
            .map(sanitize_cli_text)
            .unwrap_or_else(|| format!("orca {label} reported error"));
        return Err(err);
    }
    Ok(val.get("result").cloned().unwrap_or(val))
}

fn extract_items<'a>(root: &'a Value, keys: &[&str]) -> &'a [Value] {
    if let Some(arr) = root.as_array() {
        return arr;
    }
    for key in keys {
        if let Some(arr) = root.get(*key).and_then(Value::as_array) {
            return arr;
        }
    }
    &[]
}

fn non_empty_str_field(item: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(raw) = item.get(*key).and_then(Value::as_str) {
            let clean = sanitize_cli_text(raw);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

pub fn parse_orca_worktrees_json(raw: &str) -> Result<Vec<OrcaWorktreeSummary>, String> {
    let root = parse_orca_json_envelope(raw, "worktree list")?;
    let items = extract_items(&root, &["worktrees", "items", "list"]);
    let mut out = Vec::new();
    for item in items {
        let Some(raw_id) = non_empty_str_field(item, &["id", "identity"]) else {
            continue;
        };
        let id = strip_abs_path_if_needed(&raw_id);
        // Intentionally ignore `home`, `path`, tokens, cookies, and credentials.
        let display_name = non_empty_str_field(item, &["displayName", "display_name", "name"])
            .unwrap_or_else(|| id.clone());
        let branch = non_empty_str_field(item, &["branch"]);
        let is_main = item
            .get("isMain")
            .or_else(|| item.get("is_main"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        out.push(OrcaWorktreeSummary {
            id,
            display_name,
            branch,
            is_main,
        });
    }
    Ok(out)
}

pub fn parse_orca_bots_json(raw: &str) -> Result<Vec<OrcaBotSummary>, String> {
    let root = parse_orca_json_envelope(raw, "bot list")?;
    let items = extract_items(&root, &["bots", "items", "list"]);
    let mut out = Vec::new();
    for item in items {
        let Some(raw_id) = non_empty_str_field(item, &["id", "name"]) else {
            continue;
        };
        let id = strip_abs_path_if_needed(&raw_id);
        // Intentionally ignore `home`, tokens, cookies, credentials, and filesystem paths.
        let name = non_empty_str_field(item, &["name", "displayName", "display_name"])
            .unwrap_or_else(|| id.clone());
        let status = non_empty_str_field(item, &["status", "state"]);
        out.push(OrcaBotSummary { id, name, status });
    }
    Ok(out)
}

pub fn parse_orca_browser_tabs_json(raw: &str) -> Result<Vec<OrcaBrowserTabSummary>, String> {
    let root = parse_orca_json_envelope(raw, "browser tab list")?;
    let items = extract_items(&root, &["tabs", "browserTabs", "items", "list"]);
    let mut out = Vec::new();
    for item in items {
        let Some(id) = non_empty_str_field(item, &["id", "tabId", "tab_id"]) else {
            continue;
        };
        let title = non_empty_str_field(item, &["title"]).unwrap_or_default();
        // Intentionally ignore cookies, tokens, storage, and profile paths.
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| sanitize_url(u, false));
        out.push(OrcaBrowserTabSummary { id, title, url });
    }
    Ok(out)
}

pub fn parse_orca_agent_sessions_json(raw: &str) -> Result<Vec<OrcaAgentSessionSummary>, String> {
    let root = parse_orca_json_envelope(raw, "agent list")?;
    let items = extract_items(&root, &["sessions", "agents", "items", "list"]);
    let mut out = Vec::new();
    for item in items {
        let Some(id) = non_empty_str_field(
            item,
            &[
                "orcaSessionId",
                "orca_session_id",
                "sessionId",
                "session_id",
                "id",
            ],
        ) else {
            continue;
        };
        // Intentionally ignore `home`, `path`, tokens, cookies, and credentials.
        let agent = non_empty_str_field(item, &["agent", "agentId", "agent_id", "provider"]);
        let title = non_empty_str_field(item, &["title", "name", "summary"]);
        let status = non_empty_str_field(item, &["status", "state"]);
        out.push(OrcaAgentSessionSummary {
            id,
            agent,
            title,
            status,
        });
    }
    Ok(out)
}

pub fn parse_orca_references_json(raw: &str) -> Result<Vec<OrcaReferenceSummary>, String> {
    let root = parse_orca_json_envelope(raw, "reference list")?;
    let items = extract_items(&root, &["references", "items", "list"]);
    let mut out = Vec::new();
    for item in items {
        let kind =
            non_empty_str_field(item, &["kind", "type"]).unwrap_or_else(|| "reference".to_string());
        let title = non_empty_str_field(item, &["title", "label", "key"]).unwrap_or_default();
        // References allow HTTPS URLs only; strip query/fragment/credentials.
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| sanitize_url(u, true));
        if title.is_empty() && url.is_none() {
            continue;
        }
        out.push(OrcaReferenceSummary { kind, title, url });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_worktrees_strips_home_and_abs_paths() {
        let raw = r#"{
            "ok": true,
            "result": {
                "worktrees": [
                    {
                        "id": "repo-1::/Users/secret/orca/workspaces/jeo-bot",
                        "displayName": "jeo-bot",
                        "branch": "main",
                        "isMain": true,
                        "home": "/Users/secret/.orca",
                        "token": "tok_should_be_ignored"
                    },
                    {
                        "id": "wt-2",
                        "name": "feature-a",
                        "branch": "feat/a",
                        "is_main": false
                    }
                ]
            }
        }"#;
        let parsed = parse_orca_worktrees_json(raw).expect("worktrees parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "repo-1::jeo-bot");
        assert_eq!(parsed[0].display_name, "jeo-bot");
        assert_eq!(parsed[0].branch.as_deref(), Some("main"));
        assert!(parsed[0].is_main);
        assert_eq!(parsed[1].id, "wt-2");
        assert_eq!(parsed[1].display_name, "feature-a");
        assert!(!parsed[1].is_main);
    }

    #[test]
    fn parse_bots_and_agent_sessions_from_envelopes_and_arrays() {
        let bots_raw = r#"[
            {"id":"bot-1","name":"Reviewer","status":"online","home":"/Users/me/.orca/bots/bot-1","cookie":"abc"},
            {"name":"Helper","state":"idle"}
        ]"#;
        let bots = parse_orca_bots_json(bots_raw).expect("bots parse");
        assert_eq!(bots.len(), 2);
        assert_eq!(bots[0].id, "bot-1");
        assert_eq!(bots[0].name, "Reviewer");
        assert_eq!(bots[0].status.as_deref(), Some("online"));
        assert_eq!(bots[1].id, "Helper");
        assert_eq!(bots[1].status.as_deref(), Some("idle"));

        let sessions_raw = r#"{
            "ok": true,
            "result": {
                "agents": [
                    {
                        "orcaSessionId": "sess-42",
                        "agent": "codex",
                        "title": "Fix parser",
                        "status": "working",
                        "path": "/Users/me/repo"
                    }
                ]
            }
        }"#;
        let sessions = parse_orca_agent_sessions_json(sessions_raw).expect("sessions parse");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "sess-42");
        assert_eq!(sessions[0].agent.as_deref(), Some("codex"));
        assert_eq!(sessions[0].title.as_deref(), Some("Fix parser"));
        assert_eq!(sessions[0].status.as_deref(), Some("working"));
    }

    #[test]
    fn url_sanitization_drops_bad_schemes_and_query_secrets() {
        let tabs_raw = r#"{
            "ok": true,
            "result": {
                "tabs": [
                    {"id":"t1","title":"Docs","url":"https://user:pass@example.com/docs/page?token=supersecret#frag"},
                    {"id":"t2","title":"Local","url":"http://localhost:3000/status?api_key=xyz"},
                    {"id":"t3","title":"Evil","url":"javascript:alert(1)"},
                    {"id":"t4","title":"Data","url":"data:text/html,<script>alert(1)</script>"},
                    {"id":"t5","title":"File","url":"file:///etc/passwd"}
                ]
            }
        }"#;
        let tabs = parse_orca_browser_tabs_json(tabs_raw).expect("tabs parse");
        assert_eq!(tabs.len(), 5);
        assert_eq!(
            tabs[0].url.as_deref(),
            Some("https://example.com/docs/page")
        );
        assert_eq!(tabs[1].url.as_deref(), Some("http://localhost:3000/status"));
        assert_eq!(tabs[2].url, None);
        assert_eq!(tabs[3].url, None);
        assert_eq!(tabs[4].url, None);

        let refs_raw = r#"{
            "ok": true,
            "result": {
                "references": [
                    {"kind":"pr","title":"PR #12","url":"https://token@github.com/org/repo/pull/12?access_token=secret"},
                    {"kind":"issue","title":"Plain HTTP","url":"http://example.com/issues/5"},
                    {"kind":"xss","title":"Bad","url":"javascript:void(0)"}
                ]
            }
        }"#;
        let refs = parse_orca_references_json(refs_raw).expect("refs parse");
        assert_eq!(refs.len(), 3);
        assert_eq!(
            refs[0].url.as_deref(),
            Some("https://github.com/org/repo/pull/12")
        );
        assert_eq!(refs[1].url, None);
        assert_eq!(refs[2].url, None);
    }

    #[test]
    fn worktree_selector_validation_blocks_injection_and_traversal() {
        assert_eq!(validate_orca_worktree_selector("active").unwrap(), "active");
        assert_eq!(
            validate_orca_worktree_selector("branch:feat/readonly-bridge").unwrap(),
            "branch:feat/readonly-bridge"
        );
        for bad in [
            "",
            "   ",
            "-flag",
            "--worktree=x",
            "path:../secret",
            "foo;rm -rf /",
            "foo|cat",
            "foo&&whoami",
            "foo$(id)",
            "foo`id`",
            "foo\nbar",
            "foo\x1bbar",
            "foo\0bar",
        ] {
            assert!(
                validate_orca_worktree_selector(bad).is_err(),
                "expected selector to be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn missing_orca_binary_degrades_gracefully() {
        let bridge = OrcaAccountBridge::new("definitely-missing-orca-binary-jeobts-test");
        let surfaces = bridge.probe_workspace_surfaces();
        assert!(!surfaces.available);
        assert!(surfaces.error.is_some());
        assert!(surfaces.worktrees.is_empty());
        assert!(surfaces.bots.is_empty());
        assert!(surfaces.browser_tabs.is_empty());
        assert!(surfaces.agent_sessions.is_empty());
        assert!(surfaces.references.is_empty());
        assert!(bridge.list_references("active").is_err());
    }

    #[test]
    fn parse_envelope_surfaces_orca_error() {
        let raw = r#"{"ok":false,"error":"runtime stopped"}"#;
        let err = parse_orca_worktrees_json(raw).expect_err("should fail");
        assert!(err.contains("runtime stopped"));
    }
}
