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
                message: "Orca Antigravity accounts do not have a 'system' default; pass an account id or email from `jeo-bot auth status`".to_string(),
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
            "Selected '{orca_id}' account in Orca for new Orca-launched sessions. Direct CLI execution by jeo-bot uses each CLI's own login session (run `{}` if direct CLI status is signed out).",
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
                message: "Orca does not support `orca account add --agent antigravity`; run `jeo-bot auth login agy` (official `agy login`) and save it in Orca Settings > AI Provider Accounts".to_string(),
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
        let mut child = {
            let _spawn_guard = crate::spawn_lock();
            std::process::Command::new(&self.bin)
                .args(["account", "add", "--agent", orca_id])
                .env_clear()
                .envs(&env)
                .stdin(std::process::Stdio::inherit())
                .stdout(stdout_cfg)
                .stderr(std::process::Stdio::inherit())
                .spawn()
        }
        .map_err(|e| AiError::Cli {
            provider: "orca",
            message: format!("failed to spawn '{}': {e}", self.bin),
            retryable: false,
        })?;
        let status = child.wait().map_err(|e| AiError::Cli {
            provider: "orca",
            message: format!("failed waiting for '{}': {e}", self.bin),
            retryable: false,
        })?;
        Ok(status.code().unwrap_or(1))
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
