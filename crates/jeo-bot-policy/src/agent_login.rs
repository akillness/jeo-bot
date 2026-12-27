//! Policy validation and workspace/confirmation gates for local CLI agents
//! (`agy`, `claude`, `codex`, `jeo`, plus extensible adapters) and Orca account selectors.

use jeo_bot_types::{AccessMode, AgentRole, BotConfig, CliAgentKind};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

pub const MAX_AGENT_NAME_LEN: usize = 32;
pub const MAX_AGENT_MODEL_LEN: usize = 128;
pub const MAX_ORCA_ACCOUNT_SELECTOR_LEN: usize = 160;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AgentLoginPolicyError {
    #[error("invalid CLI agent name (expected: agy, claude, codex, jeo, gemini, opencode, pi)")]
    InvalidAgent,
    #[error("invalid agent model identifier: must be 1..=128 safe characters without leading '-' or path traversal")]
    InvalidModel,
    #[error("invalid Orca account selector: must be 1..=160 safe characters without leading '-', control chars, or shell metacharacters")]
    InvalidAccountSelector,
    #[error("invalid coding workspace: {0}")]
    InvalidCodingWorkspace(String),
    #[error("coding agent denied: {0}")]
    CodingDenied(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodingAgentGateDecision {
    pub allowed: bool,
    pub needs_confirm: bool,
    pub reason: Option<String>,
}

pub fn validate_cli_agent_name(raw: &str) -> Result<CliAgentKind, AgentLoginPolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_AGENT_NAME_LEN
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(AgentLoginPolicyError::InvalidAgent);
    }
    CliAgentKind::from_str(trimmed).map_err(|_| AgentLoginPolicyError::InvalidAgent)
}

pub fn validate_agent_model_id(model: &str) -> Result<String, AgentLoginPolicyError> {
    let trimmed = model.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_AGENT_MODEL_LEN
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains(['\\', '?', '#', '\0'])
        || trimmed
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(AgentLoginPolicyError::InvalidModel);
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b':'))
    {
        return Err(AgentLoginPolicyError::InvalidModel);
    }
    Ok(trimmed.to_string())
}

pub fn validate_orca_account_selector(selector: &str) -> Result<String, AgentLoginPolicyError> {
    let trimmed = selector.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ORCA_ACCOUNT_SELECTOR_LEN
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.chars().any(|c| c.is_ascii_control() || c == '\x7f')
        || trimmed.contains([';', '|', '&', '$', '`', '<', '>', '\\', '\r', '\n', '\0'])
    {
        return Err(AgentLoginPolicyError::InvalidAccountSelector);
    }
    Ok(trimmed.to_string())
}

pub fn validate_coding_workspace_path(
    workspace: &Path,
    extra_forbidden_roots: &[&Path],
) -> Result<PathBuf, AgentLoginPolicyError> {
    let raw = workspace.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || raw
            .chars()
            .any(|c| c == '\0' || c == '\r' || c == '\n' || c.is_ascii_control())
    {
        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
            "path is empty, starts with '-', or contains control characters".to_string(),
        ));
    }
    let canonical = fs::canonicalize(workspace).map_err(|e| {
        AgentLoginPolicyError::InvalidCodingWorkspace(format!("cannot canonicalize path: {e}"))
    })?;
    if !canonical.is_dir() {
        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
            "workspace path is not a directory".to_string(),
        ));
    }
    if canonical.parent().is_none() {
        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
            "filesystem root cannot be used as a coding workspace".to_string(),
        ));
    }

    if let Ok(home_raw) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        if !home_raw.trim().is_empty() {
            let home_canon =
                fs::canonicalize(&home_raw).unwrap_or_else(|_| PathBuf::from(&home_raw));
            if canonical == home_canon {
                return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
                    "home directory cannot be used directly as a coding workspace".to_string(),
                ));
            }
            for rel in [
                ".jeo-bot",
                ".jeo",
                ".claude",
                ".codex",
                ".ssh",
                ".aws",
                ".gnupg",
                ".kube",
                ".docker",
                ".config",
                "Library/Application Support/orca",
            ] {
                let protected = home_canon.join(rel);
                let target_root = fs::canonicalize(&protected).unwrap_or(protected);
                if target_root.is_absolute()
                    && (canonical.starts_with(&target_root) || target_root.starts_with(&canonical))
                {
                    return Err(AgentLoginPolicyError::InvalidCodingWorkspace(format!(
                        "workspace overlaps protected directory '{rel}'"
                    )));
                }
            }
        }
    }

    for sys_root in [
        "/etc",
        "/private/etc",
        "/var",
        "/private/var/db",
        "/usr",
        "/bin",
        "/sbin",
        "/System",
        "/Library",
    ] {
        let p = Path::new(sys_root);
        let target_root = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if target_root.is_absolute() && canonical.starts_with(&target_root) {
            // Note: on macOS `/tmp` -> `/private/tmp`, which is NOT under `/private/var/db` or `/var`.
            // Wait: canonicalize("/var") is "/private/var", so allow temp dirs under `/var/folders` / `/private/var/folders`.
            if sys_root == "/var" {
                let tmp_folders = Path::new("/private/var/folders");
                let tmp_v = Path::new("/var/folders");
                if canonical.starts_with(tmp_folders) || canonical.starts_with(tmp_v) {
                    continue;
                }
            }
            return Err(AgentLoginPolicyError::InvalidCodingWorkspace(format!(
                "workspace overlaps protected system root '{sys_root}'"
            )));
        }
    }

    for root in extra_forbidden_roots {
        let target_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if target_root.is_absolute()
            && (canonical.starts_with(&target_root) || target_root.starts_with(&canonical))
        {
            return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
                "workspace overlaps forbidden config root".to_string(),
            ));
        }
    }

    Ok(canonical)
}

pub fn evaluate_coding_agent_policy(
    bot: Option<&BotConfig>,
    role: AgentRole,
    dry_run: bool,
    confirm_owner: bool,
) -> Result<CodingAgentGateDecision, AgentLoginPolicyError> {
    if role == AgentRole::Chat {
        return Ok(CodingAgentGateDecision {
            allowed: true,
            needs_confirm: false,
            reason: None,
        });
    }
    if let Some(b) = bot {
        if b.paused {
            return Err(AgentLoginPolicyError::CodingDenied(format!(
                "bot '{}' is paused",
                b.slug
            )));
        }
        if b.access_mode == AccessMode::Readonly && !dry_run {
            return Err(AgentLoginPolicyError::CodingDenied(format!(
                "bot '{}' has access_mode 'readonly'; pass --dry-run or switch access_mode to worktree-write/full for coding tasks",
                b.slug
            )));
        }
    }
    if dry_run {
        return Ok(CodingAgentGateDecision {
            allowed: true,
            needs_confirm: false,
            reason: Some("dry-run preview (no files modified)".to_string()),
        });
    }
    if confirm_owner {
        return Ok(CodingAgentGateDecision {
            allowed: true,
            needs_confirm: false,
            reason: Some("owner confirmed write-capable coding run".to_string()),
        });
    }
    if let Some(b) = bot {
        if b.access_mode == AccessMode::Full && b.role == Some(AgentRole::Coding) {
            return Ok(CodingAgentGateDecision {
                allowed: true,
                needs_confirm: false,
                reason: Some("bot policy allows autonomous coding runs".to_string()),
            });
        }
    }
    Ok(CodingAgentGateDecision {
        allowed: true,
        needs_confirm: true,
        reason: Some(
            "write-capable coding agent run requires owner confirmation (--confirm-owner) or --dry-run"
                .to_string(),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_tmp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("jeo-bot-pol-agent-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn validators_reject_injection_and_never_echo_secrets() {
        let secret = format!("{}-{}-{}", "sk", "ant", "api03-SECRETTOKEN12345");
        let e1 = validate_cli_agent_name(&secret).unwrap_err().to_string();
        assert!(!e1.contains("SECRETTOKEN"));
        assert!(validate_cli_agent_name("-agy").is_err());
        assert!(validate_cli_agent_name("agy\0").is_err());
        assert_eq!(validate_cli_agent_name("agy").unwrap(), CliAgentKind::Agy);
        assert_eq!(
            validate_cli_agent_name("codex").unwrap(),
            CliAgentKind::Codex
        );

        let e2 = validate_agent_model_id(&format!("--model {secret}"))
            .unwrap_err()
            .to_string();
        assert!(!e2.contains("SECRETTOKEN"));
        assert!(validate_agent_model_id("-bad").is_err());
        assert!(validate_agent_model_id("a/../b").is_err());
        assert_eq!(
            validate_agent_model_id("antigravity/gemini-4-neon-high").unwrap(),
            "antigravity/gemini-4-neon-high"
        );

        assert!(validate_orca_account_selector("alice@example.test").is_ok());
        assert!(validate_orca_account_selector("system").is_ok());
        assert!(validate_orca_account_selector("--help").is_err());
        assert!(validate_orca_account_selector("alice;rm -rf /").is_err());
        assert!(validate_orca_account_selector("alice$(id)").is_err());
        assert!(validate_orca_account_selector("alice\nline2").is_err());
    }

    #[test]
    fn coding_workspace_blocks_root_home_and_sensitive_dirs() {
        assert!(validate_coding_workspace_path(Path::new("/"), &[]).is_err());
        assert!(validate_coding_workspace_path(Path::new("-rf"), &[]).is_err());
        assert!(validate_coding_workspace_path(Path::new("/etc"), &[]).is_err());

        let ws = make_tmp_dir("ok-ws");
        let extra = make_tmp_dir("forbidden-cfg");
        assert!(validate_coding_workspace_path(&ws, &[extra.as_path()]).is_ok());
        assert!(validate_coding_workspace_path(&extra, &[extra.as_path()]).is_err());

        let nested = extra.join("sub");
        fs::create_dir_all(&nested).unwrap();
        assert!(validate_coding_workspace_path(&nested, &[extra.as_path()]).is_err());

        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(home);
            if h.is_dir() {
                assert!(validate_coding_workspace_path(&h, &[]).is_err());
            }
        }
        let _ = fs::remove_dir_all(&ws);
        let _ = fs::remove_dir_all(&extra);
    }

    #[test]
    fn coding_gate_enforces_readonly_and_owner_confirm() {
        let mut bot = BotConfig {
            version: 1,
            slug: "coder".into(),
            name: "Coder".into(),
            description: String::new(),
            access_mode: AccessMode::Readonly,
            workspace: "/tmp".into(),
            model: None,
            provider: None,
            agent: Some(CliAgentKind::Codex),
            role: Some(AgentRole::Coding),
            orca_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            paused: false,
            template_id: None,
            imported_from: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        assert!(evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, false, false).is_err());
        let dry = evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, true, false).unwrap();
        assert!(dry.allowed && !dry.needs_confirm);

        bot.access_mode = AccessMode::WorktreeWrite;
        let needs =
            evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, false, false).unwrap();
        assert!(needs.allowed && needs.needs_confirm);
        let confirmed =
            evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, false, true).unwrap();
        assert!(confirmed.allowed && !confirmed.needs_confirm);

        bot.access_mode = AccessMode::Full;
        let auto =
            evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, false, false).unwrap();
        assert!(auto.allowed && !auto.needs_confirm);

        bot.paused = true;
        assert!(evaluate_coding_agent_policy(Some(&bot), AgentRole::Coding, true, true).is_err());
    }
}
