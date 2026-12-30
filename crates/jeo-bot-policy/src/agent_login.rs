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
pub const MAX_MANAGED_ACCOUNT_ID_LEN: usize = 48;
pub const MAX_MANAGED_ACCOUNT_LABEL_LEN: usize = 64;
pub const ACCOUNT_COOLDOWN_MIN_SECS: u64 = 60;
pub const ACCOUNT_COOLDOWN_MAX_SECS: u64 = 3600;
pub const JEO_UPSTREAM_PROVIDERS: [&str; 5] =
    ["anthropic", "openai", "gemini", "antigravity", "ollama"];

/// Compute a bounded exponential account cooldown (`60s..=3600s`).
/// Honors an explicit Retry-After hint when present, clamped to `[60, 3600]`.
pub fn compute_account_cooldown_secs(
    consecutive_failures: u32,
    retry_after_hint_secs: Option<u64>,
) -> u64 {
    if let Some(hint) = retry_after_hint_secs.filter(|v| *v > 0) {
        return hint.clamp(ACCOUNT_COOLDOWN_MIN_SECS, ACCOUNT_COOLDOWN_MAX_SECS);
    }
    let exp = consecutive_failures.saturating_sub(1).min(6);
    let raw = ACCOUNT_COOLDOWN_MIN_SECS.saturating_mul(1u64 << exp);
    raw.clamp(ACCOUNT_COOLDOWN_MIN_SECS, ACCOUNT_COOLDOWN_MAX_SECS)
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AgentLoginPolicyError {
    #[error("invalid CLI agent name (expected: agy, claude, codex, jeo, gemini, opencode, pi, grok, cursor, copilot, kimi, kiro, goose, hermes, qwen-code, cline, droid, devin)")]
    InvalidAgent,
    #[error("invalid agent model identifier: must be 1..=128 safe characters without leading '-' or path traversal")]
    InvalidModel,
    #[error("invalid Orca account selector: must be 1..=160 safe characters without leading '-', control chars, or shell metacharacters")]
    InvalidAccountSelector,
    #[error("invalid managed account ID: must be 1..=48 lowercase alphanumeric/underscore/hyphen characters starting with [a-z0-9] and not 'system'")]
    InvalidManagedAccountId,
    #[error("invalid managed account label: must be 1..=64 safe characters without leading '-', path separators, or control characters")]
    InvalidManagedAccountLabel,
    #[error(
        "invalid jeo upstream provider (expected: anthropic, openai, gemini, antigravity, ollama)"
    )]
    InvalidJeoProvider,
    #[error("managed profile directory containment failed: {0}")]
    ProfileDirContainment(String),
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

pub fn validate_managed_account_id(raw: &str) -> Result<String, AgentLoginPolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_MANAGED_ACCOUNT_ID_LEN
        || trimmed.eq_ignore_ascii_case("system")
        || trimmed.contains("..")
        || trimmed.contains(['/', '\\', '@', '\0'])
        || trimmed.starts_with('-')
    {
        return Err(AgentLoginPolicyError::InvalidManagedAccountId);
    }
    let bytes = trimmed.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Err(AgentLoginPolicyError::InvalidManagedAccountId);
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(AgentLoginPolicyError::InvalidManagedAccountId);
    }
    Ok(trimmed.to_string())
}

pub fn validate_managed_account_label(raw: &str) -> Result<String, AgentLoginPolicyError> {
    if raw.contains('\0') || raw.contains(['/', '\\']) {
        return Err(AgentLoginPolicyError::InvalidManagedAccountLabel);
    }
    let stripped = crate::strip_ansi_bidi_and_controls(raw);
    let trimmed = stripped.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.chars().count() > MAX_MANAGED_ACCOUNT_LABEL_LEN
    {
        return Err(AgentLoginPolicyError::InvalidManagedAccountLabel);
    }
    let masked = jeo_bot_types::mask_email_in_text(trimmed);
    let final_len = masked.chars().count();
    if final_len == 0 || final_len > MAX_MANAGED_ACCOUNT_LABEL_LEN {
        return Err(AgentLoginPolicyError::InvalidManagedAccountLabel);
    }
    Ok(masked)
}

pub fn validate_jeo_upstream_provider(raw: &str) -> Result<String, AgentLoginPolicyError> {
    let norm = raw.trim().to_ascii_lowercase();
    if norm.is_empty()
        || norm.starts_with('-')
        || norm.chars().any(|c| c.is_ascii_control())
        || !JEO_UPSTREAM_PROVIDERS.contains(&norm.as_str())
    {
        return Err(AgentLoginPolicyError::InvalidJeoProvider);
    }
    Ok(norm)
}

pub fn validate_managed_profile_dir_containment(
    accounts_root: &Path,
    profile_dir: &Path,
) -> Result<PathBuf, AgentLoginPolicyError> {
    let root_meta = fs::symlink_metadata(accounts_root).map_err(|e| {
        AgentLoginPolicyError::ProfileDirContainment(format!("cannot inspect accounts root: {e}"))
    })?;
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return Err(AgentLoginPolicyError::ProfileDirContainment(
            "accounts root must be a real directory (not a symlink)".to_string(),
        ));
    }
    let canon_root = fs::canonicalize(accounts_root).map_err(|e| {
        AgentLoginPolicyError::ProfileDirContainment(format!(
            "cannot canonicalize accounts root: {e}"
        ))
    })?;
    // Walk relative components if profile_dir starts with accounts_root so intermediate symlinks
    // (such as $accounts_root/<agent>) are caught too.
    if let Ok(rel) = profile_dir.strip_prefix(accounts_root) {
        let mut cursor = accounts_root.to_path_buf();
        for comp in rel.components() {
            match comp {
                std::path::Component::Normal(seg) => {
                    cursor.push(seg);
                    if let Ok(m) = fs::symlink_metadata(&cursor) {
                        if m.file_type().is_symlink() {
                            return Err(AgentLoginPolicyError::ProfileDirContainment(
                                "managed profile path contains a symlink".to_string(),
                            ));
                        }
                    }
                }
                std::path::Component::CurDir => {}
                _ => {
                    return Err(AgentLoginPolicyError::ProfileDirContainment(
                        "managed profile path contains unsafe component".to_string(),
                    ));
                }
            }
        }
    }
    let prof_meta = fs::symlink_metadata(profile_dir).map_err(|e| {
        AgentLoginPolicyError::ProfileDirContainment(format!("cannot inspect profile dir: {e}"))
    })?;
    if prof_meta.file_type().is_symlink() || !prof_meta.file_type().is_dir() {
        return Err(AgentLoginPolicyError::ProfileDirContainment(
            "managed profile dir must be a real directory (not a symlink)".to_string(),
        ));
    }
    let canon_profile = fs::canonicalize(profile_dir).map_err(|e| {
        AgentLoginPolicyError::ProfileDirContainment(format!(
            "cannot canonicalize profile dir: {e}"
        ))
    })?;
    if !canon_profile.starts_with(&canon_root) || canon_profile == canon_root {
        return Err(AgentLoginPolicyError::ProfileDirContainment(
            "managed profile directory escapes accounts root".to_string(),
        ));
    }
    Ok(canon_profile)
}

pub fn validate_coding_workspace_path(
    workspace: &Path,
    extra_forbidden_roots: &[&Path],
) -> Result<PathBuf, AgentLoginPolicyError> {
    let home_env = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    validate_coding_workspace_path_with_home(workspace, home_env.as_deref(), extra_forbidden_roots)
}

pub fn validate_coding_workspace_path_with_home(
    workspace: &Path,
    home_dir: Option<&Path>,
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
    let canonical = crate::sandbox::validate_non_symlink_workspace_dir(workspace)
        .map_err(|e| AgentLoginPolicyError::InvalidCodingWorkspace(e.to_string()))?;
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
    if canonical == Path::new("/Users") || canonical == Path::new("/home") {
        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
            "users root directory cannot be used as a coding workspace".to_string(),
        ));
    }

    if let Some(home_raw) = home_dir {
        if !home_raw.as_os_str().is_empty() {
            let home_canon = fs::canonicalize(home_raw).unwrap_or_else(|_| home_raw.to_path_buf());
            if canonical == home_canon || home_canon.starts_with(&canonical) {
                return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
                    "home directory or its ancestor cannot be used as a coding workspace"
                        .to_string(),
                ));
            }
            if let Ok(rel) = canonical.strip_prefix(&home_canon) {
                if let Some(std::path::Component::Normal(first)) = rel.components().next() {
                    let first_str = first.to_string_lossy();
                    if first_str.starts_with('.') {
                        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(format!(
                            "workspace overlaps protected dot-directory '{first_str}' under HOME"
                        )));
                    }
                    if first_str.eq_ignore_ascii_case("library") {
                        return Err(AgentLoginPolicyError::InvalidCodingWorkspace(
                            "workspace overlaps protected '~/Library' directory".to_string(),
                        ));
                    }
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
        "/opt",
        "/Applications",
        "/Volumes",
    ] {
        let p = Path::new(sys_root);
        let target_root = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if target_root.is_absolute() && canonical.starts_with(&target_root) {
            // On macOS `/var` -> `/private/var`, so allow temp dirs under `/var/folders` / `/private/var/folders`.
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
    http_origin: bool,
    target_workspace: Option<&Path>,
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
    if http_origin {
        return Ok(CodingAgentGateDecision {
            allowed: true,
            needs_confirm: true,
            reason: Some(
                "HTTP-origin coding runs always require owner HITL confirmation".to_string(),
            ),
        });
    }
    if let Some(b) = bot {
        if b.access_mode == AccessMode::Full && b.role == Some(AgentRole::Coding) {
            let ws_matches_stored = match (b.coding_workspace.as_deref(), target_workspace) {
                (Some(stored), Some(target)) if !stored.trim().is_empty() => {
                    let s_canon =
                        fs::canonicalize(stored).unwrap_or_else(|_| PathBuf::from(stored));
                    let t_canon = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
                    s_canon == t_canon
                }
                _ => false,
            };
            if ws_matches_stored {
                return Ok(CodingAgentGateDecision {
                    allowed: true,
                    needs_confirm: false,
                    reason: Some(
                        "bot policy allows autonomous coding runs in stored coding_workspace"
                            .to_string(),
                    ),
                });
            }
            return Ok(CodingAgentGateDecision {
                allowed: true,
                needs_confirm: true,
                reason: Some(
                    "coding workspace differs from bot's stored coding_workspace (or none is configured); pass --confirm-owner to approve"
                        .to_string(),
                ),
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
    fn coding_workspace_blocks_dotfiles_library_and_os_roots() {
        let fake_home = make_tmp_dir("fake-home");
        for rel in [
            ".gemini",
            ".local/share/opencode",
            ".pi",
            ".agents",
            ".cargo/bin",
            ".jeo-bot",
            ".ssh",
            "Library/Keychains",
            "Library/LaunchAgents",
            "Library/Application Support/orca",
        ] {
            let p = fake_home.join(rel);
            fs::create_dir_all(&p).unwrap();
            assert!(
                validate_coding_workspace_path_with_home(&p, Some(&fake_home), &[]).is_err(),
                "expected {rel} under fake HOME to be denied"
            );
        }
        let ok_proj = fake_home.join("projects/demo");
        fs::create_dir_all(&ok_proj).unwrap();
        assert!(validate_coding_workspace_path_with_home(&ok_proj, Some(&fake_home), &[]).is_ok());

        for sys in ["/opt", "/Applications", "/Volumes", "/Users", "/home"] {
            let p = Path::new(sys);
            if p.is_dir() {
                assert!(
                    validate_coding_workspace_path_with_home(p, Some(&fake_home), &[]).is_err(),
                    "expected system root {sys} to be denied"
                );
            }
        }
        let _ = fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn coding_gate_enforces_readonly_http_origin_and_workspace_confinement() {
        let ws_allowed = make_tmp_dir("ws-allowed");
        let ws_other = make_tmp_dir("ws-other");
        let mut bot = BotConfig {
            version: 1,
            slug: "coder".into(),
            name: "Coder".into(),
            description: String::new(),
            access_mode: AccessMode::Readonly,
            workspace: ws_allowed.to_string_lossy().to_string(),
            model: None,
            provider: None,
            agent: Some(CliAgentKind::Codex),
            role: Some(AgentRole::Coding),
            orca_account: None,
            managed_account: None,
            coding_workspace: Some(ws_allowed.to_string_lossy().to_string()),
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
        assert!(evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            false,
            Some(&ws_allowed),
        )
        .is_err());
        let dry = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            true,
            false,
            false,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(dry.allowed && !dry.needs_confirm);

        bot.access_mode = AccessMode::WorktreeWrite;
        let needs = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            false,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(needs.allowed && needs.needs_confirm);
        let confirmed = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            true,
            false,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(confirmed.allowed && !confirmed.needs_confirm);

        // Full+Coding over CLI is autonomous ONLY in stored coding_workspace.
        bot.access_mode = AccessMode::Full;
        let auto = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            false,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(auto.allowed && !auto.needs_confirm);

        let override_ws = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            false,
            Some(&ws_other),
        )
        .unwrap();
        assert!(override_ws.allowed && override_ws.needs_confirm);

        // HTTP-origin coding run on Full+Coding bot ALWAYS requires HITL confirmation!
        let http_run = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            true,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(http_run.allowed && http_run.needs_confirm);

        bot.coding_workspace = None;
        let no_stored = evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            false,
            false,
            false,
            Some(&ws_allowed),
        )
        .unwrap();
        assert!(no_stored.allowed && no_stored.needs_confirm);

        bot.paused = true;
        assert!(evaluate_coding_agent_policy(
            Some(&bot),
            AgentRole::Coding,
            true,
            true,
            false,
            Some(&ws_allowed),
        )
        .is_err());

        let _ = fs::remove_dir_all(&ws_allowed);
        let _ = fs::remove_dir_all(&ws_other);
    }

    #[test]
    fn managed_account_validators_and_containment_enforce_safety() {
        assert_eq!(validate_managed_account_id("work-1").unwrap(), "work-1");
        assert!(validate_managed_account_id("system").is_err());
        assert!(validate_managed_account_id("SYSTEM").is_err());
        assert!(validate_managed_account_id("../escape").is_err());
        assert!(validate_managed_account_id("-bad").is_err());
        assert!(validate_managed_account_id("alice@example.test").is_err());
        assert!(validate_managed_account_id("Upper").is_err());

        let masked = validate_managed_account_label("Work alice@example.test\x1b[31m").unwrap();
        assert!(!masked.contains("alice@example.test"), "{masked}");
        assert!(masked.contains("a***@example.test"), "{masked}");
        assert!(!masked.contains('\x1b'), "{masked}");
        assert!(validate_managed_account_label("../evil").is_err());
        assert!(validate_managed_account_label("-flag").is_err());

        for prov in ["anthropic", "openai", "gemini", "antigravity", "ollama"] {
            assert_eq!(validate_jeo_upstream_provider(prov).unwrap(), prov);
        }
        assert!(validate_jeo_upstream_provider("bogus").is_err());
        assert!(validate_jeo_upstream_provider("-x").is_err());

        let base = make_tmp_dir("acct-contain");
        let root = base.join("accounts");
        let good = root.join("claude").join("work");
        let outside = base.join("outside");
        fs::create_dir_all(&good).unwrap();
        fs::create_dir_all(&outside).unwrap();
        assert!(validate_managed_profile_dir_containment(&root, &good).is_ok());
        assert!(validate_managed_profile_dir_containment(&root, &root).is_err());
        assert!(validate_managed_profile_dir_containment(&root, &outside).is_err());

        #[cfg(unix)]
        {
            let link = root.join("claude").join("evil-link");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(validate_managed_profile_dir_containment(&root, &link).is_err());
        }
        let _ = fs::remove_dir_all(&base);
    }
}
