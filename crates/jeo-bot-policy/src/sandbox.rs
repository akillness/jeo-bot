//! Pure-safe OS `SandboxDriver` profile generator (macOS Seatbelt SBPL + Linux Bubblewrap)
//! and honest Security Posture reporting (`Enforced` vs `Prompt-Instructed`). Zero `unsafe`.

use crate::RATTLE_UPSTREAM_COMMIT;
use jeo_bot_types::{
    SandboxDriverKind, SandboxEgressPolicy, SandboxMode, SecurityControlEntry,
    SecurityPostureReport,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

pub const JEO_BOT_HOME_SECRET_FILES: &[&str] = &[
    "credentials.json",
    "accounts.json",
    "router.json",
    "webhook-secrets.json",
    "webhook-secrets.lock",
    "daemon.token",
    "state.db",
    "state.db-wal",
    "state.db-shm",
    "state.db-journal",
    "kg.db",
    "kg.db-wal",
    "kg.db-shm",
    "kg.db-journal",
    "vault.enc",
    "vault.key",
    "vault.lock",
    "activity.key",
    "activity-head.json",
    "activity-head.lock",
];

pub const USER_HOME_SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    "Library/Keychains",
    ".local/share/keyrings",
    ".config/gh",
];

pub const USER_HOME_SECRET_FILES: &[&str] = &[
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".docker/config.json",
    ".git-credentials",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SandboxError {
    #[error("sandbox driver unavailable in enforce mode on {os}: {reason}")]
    DriverUnavailable { os: String, reason: String },
    #[error("invalid sandbox path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },
    #[error("invalid sandbox configuration: {0}")]
    InvalidConfig(String),
}

#[derive(Debug, Clone)]
pub struct SandboxSpec {
    pub mode: SandboxMode,
    pub egress: SandboxEgressPolicy,
    pub workspace: PathBuf,
    pub temp_dir: PathBuf,
    pub jeo_bot_home: PathBuf,
    pub user_home: Option<PathBuf>,
    pub extra_write_allow: Vec<PathBuf>,
    pub extra_write_literal_files: Vec<PathBuf>,
    /// M-1: Pre-validated canonical linked git worktree paths resolved ONCE before profile rendering.
    /// Neither `render_seatbelt_profile` nor `build_bwrap_args` ever re-canonicalizes these paths.
    pub validated_git_paths: ValidatedGitWorktreePaths,
    /// Optional exact canonical Unix Domain Socket path allowed for `jeo-host` ↔ `jeo-cell` RPC.
    pub uds_socket_allow: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPlan {
    pub driver: SandboxDriverKind,
    pub binary: Option<PathBuf>,
    pub profile_content: Option<String>,
    pub args_prefix: Vec<String>,
    pub enforced: bool,
    pub warning: Option<String>,
}

/// M6: Strictly parses `JEO_BOT_SANDBOX_MODE` (unset/empty -> `None`; typo -> `Err`).
pub fn parse_env_sandbox_mode() -> Result<Option<SandboxMode>, SandboxError> {
    match std::env::var("JEO_BOT_SANDBOX_MODE") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                SandboxMode::from_str(trimmed)
                    .map(Some)
                    .map_err(|e| SandboxError::InvalidConfig(format!("JEO_BOT_SANDBOX_MODE: {e}")))
            }
        }
        Err(_) => Ok(None),
    }
}

/// M5: Strictly parses `JEO_BOT_SANDBOX_EGRESS` (unset/empty -> `None`; typo -> `Err`).
pub fn parse_env_sandbox_egress_opt() -> Result<Option<SandboxEgressPolicy>, SandboxError> {
    match std::env::var("JEO_BOT_SANDBOX_EGRESS") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                SandboxEgressPolicy::from_str(trimmed)
                    .map(Some)
                    .map_err(|e| {
                        SandboxError::InvalidConfig(format!("JEO_BOT_SANDBOX_EGRESS: {e}"))
                    })
            }
        }
        Err(_) => Ok(None),
    }
}

/// M6: Strictly parses `JEO_BOT_SANDBOX_EGRESS` (unset/empty -> `LoopbackOnly`; typo -> `Err`).
pub fn parse_env_sandbox_egress() -> Result<SandboxEgressPolicy, SandboxError> {
    Ok(parse_env_sandbox_egress_opt()?.unwrap_or(SandboxEgressPolicy::LoopbackOnly))
}

/// Resolves symlinks cleanly even when leaf components do not yet exist (essential on macOS
/// where `/var/...` -> `/private/var/...` and `/tmp/...` -> `/private/tmp/...`).
pub fn resolve_canonical_for_sandbox(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut cur = path.to_path_buf();
    while !cur.exists() {
        let Some(name) = cur.file_name().map(|n| n.to_os_string()) else {
            break;
        };
        missing.push(name);
        if !cur.pop() {
            return path.to_path_buf();
        }
    }
    let mut base = fs::canonicalize(&cur).unwrap_or(cur);
    for seg in missing.into_iter().rev() {
        base.push(seg);
    }
    base
}

/// H-1 + M-1 + L-1 + L-7: Pre-validated canonical write grants for a genuine linked git worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidatedGitWorktreePaths {
    pub dirs: Vec<PathBuf>,
    pub literal_files: Vec<PathBuf>,
    /// L-7: Validated `<common>/info` directories permitted ONLY for `info/refs([._-][^/]+)?`
    /// (NEVER `info/exclude` or `info/attributes`).
    pub info_refs_dirs: Vec<PathBuf>,
}

/// Backward-compatible alias for `ValidatedGitWorktreePaths`.
pub type LinkedWorktreeWriteGrants = ValidatedGitWorktreePaths;

/// M-1: Lexically resolves relative paths against `current_dir()` and strips trailing `/` and `.`
/// components without calling `fs::canonicalize`.
pub fn lexical_clean_abs_path(path: &Path) -> Result<PathBuf, SandboxError> {
    let raw = path.to_string_lossy();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace path is empty or contains control characters".to_string(),
        });
    }
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: format!("failed to resolve current directory: {e}"),
            })?
            .join(path)
    };
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::Prefix(p) => out.push(p.as_os_str()),
            std::path::Component::RootDir => out.push(comp.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            std::path::Component::Normal(s) => out.push(s),
        }
    }
    if out.as_os_str().is_empty() {
        out.push("/");
    }
    Ok(out)
}

fn is_macos_system_root_symlink(prefix: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(prefix.to_str(), Some("/var") | Some("/tmp") | Some("/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = prefix;
        false
    }
}

/// M-1 + L-1: Walks raw path components BEFORE collapsing `..` (`Component::ParentDir`) so
/// `<ws>/link/..` is caught and refused via `symlink_metadata`, while non-symlink `<ws>/sub/..`
/// resolves cleanly.
fn walk_and_reject_user_symlinks_before_collapse(
    joined: &Path,
    raw_display: &str,
) -> Result<PathBuf, SandboxError> {
    let mut cur = PathBuf::new();
    let mut missing_seen = false;
    for comp in joined.components() {
        match comp {
            std::path::Component::Prefix(p) => cur.push(p.as_os_str()),
            std::path::Component::RootDir => cur.push(comp.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::Normal(s) => {
                cur.push(s);
                if !missing_seen && !is_macos_system_root_symlink(&cur) {
                    match fs::symlink_metadata(&cur) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                return Err(SandboxError::InvalidPath {
                                    path: raw_display.to_string(),
                                    reason: format!(
                                        "workspace path component '{}' must not be a symlink",
                                        cur.display()
                                    ),
                                });
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            missing_seen = true;
                        }
                        Err(e) => {
                            return Err(SandboxError::InvalidPath {
                                path: raw_display.to_string(),
                                reason: format!(
                                    "failed to inspect workspace path component '{}': {e}",
                                    cur.display()
                                ),
                            });
                        }
                    }
                }
            }
            std::path::Component::ParentDir => {
                if missing_seen {
                    return Err(SandboxError::InvalidPath {
                        path: raw_display.to_string(),
                        reason: "cannot traverse '..' through nonexistent workspace component"
                            .to_string(),
                    });
                }
                if cur.parent().is_some() {
                    cur.pop();
                }
            }
        }
    }
    if cur.as_os_str().is_empty() {
        cur.push("/");
    }
    Ok(cur)
}

#[cfg(unix)]
fn check_logical_pwd_if_relative(raw: &Path) -> Result<(), SandboxError> {
    use std::os::unix::fs::MetadataExt;
    if raw.is_absolute() {
        return Ok(());
    }
    let Some(pwd_os) = std::env::var_os("PWD") else {
        return Ok(());
    };
    let pwd = PathBuf::from(pwd_os);
    if !pwd.is_absolute() {
        return Ok(());
    }
    let Ok(cwd) = std::env::current_dir() else {
        return Ok(());
    };
    if let (Ok(pm), Ok(cm)) = (fs::metadata(&pwd), fs::metadata(&cwd)) {
        if pm.dev() == cm.dev() && pm.ino() == cm.ino() {
            let raw_s = raw.to_string_lossy();
            let _ = walk_and_reject_user_symlinks_before_collapse(&pwd.join(raw), &raw_s)?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_logical_pwd_if_relative(_raw: &Path) -> Result<(), SandboxError> {
    Ok(())
}

/// M-1: Lexically normalizes a stored canonical path string WITHOUT calling `fs::canonicalize`.
/// Strips trailing `/` and `.` components; on macOS maps legacy leading `/var/`, `/tmp/`, `/etc/`
/// prefixes to `/private/var/`, `/private/tmp/`, `/private/etc/`.
pub fn normalize_stored_canonical_path(stored: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(stored).components() {
        match comp {
            std::path::Component::Prefix(p) => out.push(p.as_os_str()),
            std::path::Component::RootDir => out.push(comp.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            std::path::Component::Normal(s) => out.push(s),
        }
    }
    #[cfg(target_os = "macos")]
    {
        for (legacy, real) in [
            ("/var", "/private/var"),
            ("/tmp", "/private/tmp"),
            ("/etc", "/private/etc"),
        ] {
            if let Ok(rest) = out.strip_prefix(legacy) {
                let mut mapped = PathBuf::from(real);
                mapped.push(rest);
                return mapped;
            }
        }
    }
    out
}

/// L-2: Walks every non-root `Component::Normal` prefix of `path`, rejecting any symlink via
/// `fs::symlink_metadata` and returning each prefix's `(dev, ino)` identity (zero `unsafe`).
#[cfg(unix)]
fn collect_non_symlink_prefix_inodes(
    path: &Path,
    raw_display: &str,
) -> Result<Vec<(u64, u64)>, SandboxError> {
    use std::os::unix::fs::MetadataExt;
    let mut cur = PathBuf::new();
    let mut out = Vec::new();
    for comp in path.components() {
        match comp {
            std::path::Component::Prefix(p) => cur.push(p.as_os_str()),
            std::path::Component::RootDir => cur.push(comp.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if cur.parent().is_some() {
                    cur.pop();
                }
            }
            std::path::Component::Normal(s) => {
                cur.push(s);
                let meta = fs::symlink_metadata(&cur).map_err(|e| SandboxError::InvalidPath {
                    path: raw_display.to_string(),
                    reason: format!(
                        "failed to inspect workspace path component '{}': {e}",
                        cur.display()
                    ),
                })?;
                if meta.file_type().is_symlink() {
                    return Err(SandboxError::InvalidPath {
                        path: raw_display.to_string(),
                        reason: format!(
                            "workspace path component '{}' must not be a symlink",
                            cur.display()
                        ),
                    });
                }
                out.push((meta.dev(), meta.ino()));
            }
        }
    }
    Ok(out)
}

/// M-1 + L-1 + L-2: Single shared non-symlink workspace validator used by every entry point.
/// Walks raw components BEFORE collapsing `..` (catching `<ws>/link/..`), checks logical `$PWD`
/// for relative paths (including `.`), handles trailing `/` and `/.`, and verifies on Unix that
/// every non-symlink component prefix matches `(dev, ino)` after `fs::canonicalize` — accepting
/// APFS case-only and NFD/NFC Korean spelling differences while returning canonical on-disk
/// spelling and failing closed on any symlink or TOCTOU swap.
pub fn validate_non_symlink_workspace_dir(path: &Path) -> Result<PathBuf, SandboxError> {
    let raw = path.to_string_lossy();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace path is empty or contains control characters".to_string(),
        });
    }
    check_logical_pwd_if_relative(path)?;
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: format!("failed to resolve current directory: {e}"),
            })?
            .join(path)
    };
    let cleaned = walk_and_reject_user_symlinks_before_collapse(&joined, &raw)?;
    let expected = normalize_stored_canonical_path(&cleaned.to_string_lossy());
    match fs::symlink_metadata(&expected) {
        Ok(pre_meta) => {
            if pre_meta.file_type().is_symlink() {
                return Err(SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: "workspace path must not be a symlink".to_string(),
                });
            }
            if !pre_meta.is_dir() {
                return Err(SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: "workspace path must be a directory".to_string(),
                });
            }
            #[cfg(unix)]
            let expected_inodes = collect_non_symlink_prefix_inodes(&expected, &raw)?;
            let canon = fs::canonicalize(&expected).map_err(|e| SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: format!("failed to canonicalize workspace path: {e}"),
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let post_meta =
                    fs::symlink_metadata(&canon).map_err(|e| SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!("failed to stat canonical workspace path: {e}"),
                    })?;
                if post_meta.file_type().is_symlink() || !post_meta.is_dir() {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: "canonical workspace path must be a non-symlink directory"
                            .to_string(),
                    });
                }
                let canon_inodes = collect_non_symlink_prefix_inodes(&canon, &raw)?;
                if (pre_meta.dev(), pre_meta.ino()) != (post_meta.dev(), post_meta.ino())
                    || canon_inodes != expected_inodes
                {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!(
                            "workspace path changed or traversed a symlink during validation ('{}' != '{}')",
                            canon.display(),
                            expected.display()
                        ),
                    });
                }
            }
            #[cfg(not(unix))]
            if canon != expected {
                return Err(SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: format!(
                        "workspace path changed or traversed a symlink during validation ('{}' != '{}')",
                        canon.display(),
                        expected.display()
                    ),
                });
            }
            Ok(canon)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut missing = Vec::new();
            let mut anc = expected.clone();
            while fs::symlink_metadata(&anc).is_err() {
                let Some(name) = anc.file_name().map(|n| n.to_os_string()) else {
                    break;
                };
                missing.push(name);
                if !anc.pop() {
                    return Ok(expected);
                }
            }
            #[cfg(unix)]
            let anc_expected_inodes = collect_non_symlink_prefix_inodes(&anc, &raw)?;
            let anc_canon = fs::canonicalize(&anc).map_err(|err| SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: format!(
                    "failed to canonicalize workspace ancestor '{}': {err}",
                    anc.display()
                ),
            })?;
            #[cfg(unix)]
            {
                let anc_canon_inodes = collect_non_symlink_prefix_inodes(&anc_canon, &raw)?;
                if anc_canon_inodes != anc_expected_inodes {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!(
                            "workspace ancestor changed or traversed a symlink during validation ('{}' != '{}')",
                            anc_canon.display(),
                            anc.display()
                        ),
                    });
                }
            }
            #[cfg(not(unix))]
            {
                let anc_expected = normalize_stored_canonical_path(&anc.to_string_lossy());
                if anc_canon != anc_expected {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!(
                            "workspace ancestor changed or traversed a symlink during validation ('{}' != '{}')",
                            anc_canon.display(),
                            anc_expected.display()
                        ),
                    });
                }
            }
            let mut base = anc_canon;
            for seg in missing.into_iter().rev() {
                base.push(seg);
            }
            Ok(base)
        }
        Err(e) => Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: format!("failed to stat workspace path: {e}"),
        }),
    }
}

/// M-1 + L-4 + L-2: Verifies a stored canonical workspace path against the live filesystem WITHOUT
/// re-canonicalizing the stored reference, failing closed with an actionable CLI repair hint
/// on empty/relative/`~`/symlinked/drifted legacy configs (never printing `"!= ''"`). On Unix,
/// case-only and NFD/NFC spelling differences on the exact same non-symlink `(dev, ino)` chain
/// are accepted.
pub fn verify_stored_canonical_workspace_with_hint(
    stored: &str,
    label: &str,
    repair_hint: Option<&str>,
) -> Result<PathBuf, SandboxError> {
    let hint_suffix = repair_hint
        .map(|h| format!(" (repair with: {h})"))
        .unwrap_or_default();
    let trimmed = stored.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed.starts_with("~/")
        || trimmed == "~"
        || !Path::new(trimmed).is_absolute()
    {
        return Err(SandboxError::InvalidPath {
            path: stored.to_string(),
            reason: format!(
                "{label} '{trimmed}' is not an absolute canonical non-symlink path{hint_suffix}"
            ),
        });
    }
    let actual = validate_non_symlink_workspace_dir(Path::new(trimmed)).map_err(|e| {
        SandboxError::InvalidPath {
            path: stored.to_string(),
            reason: match e {
                SandboxError::InvalidPath { reason, .. } => {
                    format!("{label}: {reason}{hint_suffix}")
                }
                other => format!("{label}: {other}{hint_suffix}"),
            },
        }
    })?;
    let expected = normalize_stored_canonical_path(trimmed);
    if actual != expected {
        #[cfg(unix)]
        let same_inode_chain = matches!(
            (
                collect_non_symlink_prefix_inodes(&actual, trimmed),
                collect_non_symlink_prefix_inodes(&expected, trimmed),
            ),
            (Ok(a), Ok(b)) if !a.is_empty() && a == b
        );
        #[cfg(not(unix))]
        let same_inode_chain = false;
        if !same_inode_chain {
            return Err(SandboxError::InvalidPath {
                path: stored.to_string(),
                reason: format!(
                    "{label} canonical path drifted ('{}' != '{}'){hint_suffix}",
                    actual.display(),
                    expected.display()
                ),
            });
        }
    }
    Ok(actual)
}

/// M-1 + L-4: Verifies a stored canonical workspace path, emitting an actionable repair hint
/// if the stored path is relative, starts with `~`, traverses a symlink, or drifted.
pub fn verify_stored_canonical_workspace(
    stored: &str,
    label: &str,
) -> Result<PathBuf, SandboxError> {
    verify_stored_canonical_workspace_with_hint(stored, label, None)
}

/// M-1: Pre-validated canonical paths returned once by `validate_and_resolve_workspace_paths`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSandboxPaths {
    pub workspace: PathBuf,
    pub jeo_bot_home: PathBuf,
    pub user_home: Option<PathBuf>,
}

/// R2-L3: Returns true only for explicitly permitted workspace subtrees inside `$JEO_BOT_HOME`:
/// a single space's `browser-profile/`, `worktrees/<name>`, or `workspaces/<name>`.
/// Refuses `$JEO_BOT_HOME` itself, `spaces/`, `spaces/<slug>`, `spaces/<slug>/files`,
/// `backups/`, `telemetry/`, `bots/`, `run/`, etc.
fn is_allowed_workspace_inside_jeo_home(c_ws: &Path, c_home: &Path) -> bool {
    let spaces = c_home.join("spaces");
    let is_own_browser_profile = c_ws.starts_with(&spaces)
        && c_ws.file_name().is_some_and(|n| n == "browser-profile")
        && c_ws.parent().and_then(|p| p.parent()) == Some(spaces.as_path());
    if is_own_browser_profile {
        return true;
    }
    let worktrees = c_home.join("worktrees");
    if c_ws.starts_with(&worktrees) && c_ws != worktrees {
        return true;
    }
    let workspaces = c_home.join("workspaces");
    if c_ws.starts_with(&workspaces) && c_ws != workspaces {
        return true;
    }
    false
}

/// M-1 + L-1 + M7 + L-10 + R2-L3: Validates and resolves workspace, `JEO_BOT_HOME`, and `HOME` ONCE,
/// refusing any symlinked workspace component (including pre-collapse `..`), equal to or containing
/// `$JEO_BOT_HOME`, residing inside restricted `$JEO_BOT_HOME` paths (including `spaces/` and
/// `spaces/<slug>/files`), OR equal to or containing `$HOME`. Callers MUST reuse the returned
/// canonical paths instead of re-resolving them later.
pub fn validate_and_resolve_workspace_paths(
    workspace: &Path,
    jeo_bot_home: &Path,
    user_home: Option<&Path>,
) -> Result<ValidatedSandboxPaths, SandboxError> {
    let c_ws = validate_non_symlink_workspace_dir(workspace)?;
    let c_home = resolve_canonical_for_sandbox(jeo_bot_home);
    if c_home.starts_with(&c_ws) {
        return Err(SandboxError::InvalidPath {
            path: workspace.to_string_lossy().to_string(),
            reason: format!(
                "workspace must not equal or contain JEO_BOT_HOME ('{}')",
                c_home.display()
            ),
        });
    }
    if c_ws.starts_with(&c_home) && !is_allowed_workspace_inside_jeo_home(&c_ws, &c_home) {
        return Err(SandboxError::InvalidPath {
            path: workspace.to_string_lossy().to_string(),
            reason: format!(
                "workspace must not reside inside JEO_BOT_HOME ('{}') or its spaces/backups/telemetry directories",
                c_home.display()
            ),
        });
    }
    let c_user = user_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(resolve_canonical_for_sandbox);
    if let Some(ref cu) = c_user {
        if cu == &c_ws || cu.starts_with(&c_ws) {
            return Err(SandboxError::InvalidPath {
                path: workspace.to_string_lossy().to_string(),
                reason: format!(
                    "workspace must not equal or contain HOME ('{}')",
                    cu.display()
                ),
            });
        }
    }
    Ok(ValidatedSandboxPaths {
        workspace: c_ws,
        jeo_bot_home: c_home,
        user_home: c_user,
    })
}

/// H-1 + M-1 + M7 + L-10: Refuses any workspace/worktree path with any symlinked component,
/// equal to or containing `$JEO_BOT_HOME`, OR equal to or containing `$HOME`.
pub fn validate_workspace_paths(
    workspace: &Path,
    jeo_bot_home: &Path,
    user_home: Option<&Path>,
) -> Result<(), SandboxError> {
    let _ = validate_and_resolve_workspace_paths(workspace, jeo_bot_home, user_home)?;
    Ok(())
}

/// M7 + L-10: Refuses any workspace/worktree path equal to or containing `$JEO_BOT_HOME` or `$HOME`.
pub fn validate_workspace_not_containing_home(
    workspace: &Path,
    jeo_bot_home: &Path,
) -> Result<(), SandboxError> {
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    validate_workspace_paths(workspace, jeo_bot_home, user_home.as_deref())
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

fn is_non_symlink_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
}

fn is_unsafe_git_root(
    candidate: &Path,
    canon_jeo_home: &Path,
    canon_user_home: Option<&Path>,
) -> bool {
    if candidate == Path::new("/")
        || candidate == Path::new("/tmp")
        || candidate == Path::new("/private/tmp")
        || candidate == Path::new("/var")
        || candidate == Path::new("/private/var")
    {
        return true;
    }
    if canon_jeo_home.starts_with(candidate) || candidate.starts_with(canon_jeo_home) {
        return true;
    }
    if let Some(uh) = canon_user_home {
        if uh.starts_with(candidate) || candidate == uh {
            return true;
        }
        let lib = uh.join("Library");
        if candidate == lib || candidate.starts_with(&lib) {
            return true;
        }
    }
    false
}

/// H-1 + M-1 + L-1: Validates a genuine linked git worktree ONCE with bidirectional ownership checks:
/// 1. `<workspace>` is NOT a symlink, and `<workspace>/.git` is a regular file (NOT a symlink).
/// 2. Canonical `gitdir` has immediate parent named `"worktrees"` inside `<common>`.
/// 3. `<common>/HEAD` is a regular file and `<common>/objects` is a non-symlink directory.
/// 4. Neither `<gitdir>` nor `<common>` resides inside `<workspace>` (a sandboxed worker owns `<workspace>`!).
/// 5. `<gitdir>/commondir` (regular non-symlink) resolves canonically to `<common>`.
/// 6. `<gitdir>/gitdir` (regular non-symlink) resolves canonically to `<workspace>/.git`.
/// 7. Neither `<gitdir>` nor `<common>` is `$HOME`, under `$HOME/Library`, equal to/ancestor of
///    `$JEO_BOT_HOME`, inside `$JEO_BOT_HOME`, or a system root.
///
/// Returned paths are strictly pre-canonicalized; profile renderers MUST emit them directly without
/// calling `canonicalize` or `read_link` again (eliminating `refs` TOCTOU races).
pub fn detect_git_linked_worktree_grants(
    workspace: &Path,
    jeo_bot_home: &Path,
    user_home: Option<&Path>,
) -> ValidatedGitWorktreePaths {
    let Ok(canon_ws) = validate_non_symlink_workspace_dir(workspace) else {
        return ValidatedGitWorktreePaths::default();
    };
    let dot_git = canon_ws.join(".git");
    if !is_regular_non_symlink_file(&dot_git) {
        return ValidatedGitWorktreePaths::default();
    }
    let Ok(canon_dot_git) = fs::canonicalize(&dot_git) else {
        return ValidatedGitWorktreePaths::default();
    };
    let Ok(raw) = fs::read_to_string(&dot_git) else {
        return ValidatedGitWorktreePaths::default();
    };
    let gitdir_lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    if gitdir_lines.len() != 1 {
        return ValidatedGitWorktreePaths::default();
    }
    let Some(gd_raw) = gitdir_lines[0]
        .trim()
        .strip_prefix("gitdir:")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return ValidatedGitWorktreePaths::default();
    };
    let gd_path = if Path::new(gd_raw).is_absolute() {
        PathBuf::from(gd_raw)
    } else {
        canon_ws.join(gd_raw)
    };
    if !is_non_symlink_dir(&gd_path) {
        return ValidatedGitWorktreePaths::default();
    }
    let Ok(canon_gd) = fs::canonicalize(&gd_path) else {
        return ValidatedGitWorktreePaths::default();
    };

    // Invariant 2: `<common>/worktrees/<name>` (non-symlink parent & common dir)
    let Some(worktrees_parent) = canon_gd.parent() else {
        return ValidatedGitWorktreePaths::default();
    };
    if !is_non_symlink_dir(worktrees_parent)
        || worktrees_parent.file_name().and_then(|n| n.to_str()) != Some("worktrees")
    {
        return ValidatedGitWorktreePaths::default();
    }
    let Some(common_candidate) = worktrees_parent.parent() else {
        return ValidatedGitWorktreePaths::default();
    };
    if !is_non_symlink_dir(common_candidate) {
        return ValidatedGitWorktreePaths::default();
    }
    let Ok(canon_common) = fs::canonicalize(common_candidate) else {
        return ValidatedGitWorktreePaths::default();
    };

    // Invariant 4 (M-1): Refuse any linked gitdir or commondir residing inside `<workspace>`.
    if canon_common.starts_with(&canon_ws) || canon_gd.starts_with(&canon_ws) {
        return ValidatedGitWorktreePaths::default();
    }

    // Invariant 7: refuse unsafe roots (`$HOME`, `$HOME/Library`, `$JEO_BOT_HOME`, `/`, `/tmp`, `/var`)
    let canon_jeo_home = resolve_canonical_for_sandbox(jeo_bot_home);
    let canon_user_home = user_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(resolve_canonical_for_sandbox);
    if is_unsafe_git_root(&canon_gd, &canon_jeo_home, canon_user_home.as_deref())
        || is_unsafe_git_root(&canon_common, &canon_jeo_home, canon_user_home.as_deref())
    {
        return ValidatedGitWorktreePaths::default();
    }

    // Invariant 3: genuine git common dir has regular HEAD file and non-symlink objects dir
    if !is_regular_non_symlink_file(&canon_common.join("HEAD"))
        || !is_non_symlink_dir(&canon_common.join("objects"))
    {
        return ValidatedGitWorktreePaths::default();
    }

    // Invariant 5: `<gitdir>/commondir` (regular non-symlink) resolves canonically to `<common>`
    let commondir_file = canon_gd.join("commondir");
    if !is_regular_non_symlink_file(&commondir_file) {
        return ValidatedGitWorktreePaths::default();
    }
    let Ok(cd_raw) = fs::read_to_string(&commondir_file) else {
        return ValidatedGitWorktreePaths::default();
    };
    let cd_t = cd_raw.trim();
    if cd_t.is_empty() {
        return ValidatedGitWorktreePaths::default();
    }
    let cd_path = if Path::new(cd_t).is_absolute() {
        PathBuf::from(cd_t)
    } else {
        canon_gd.join(cd_t)
    };
    let Ok(resolved_cd) = fs::canonicalize(&cd_path) else {
        return ValidatedGitWorktreePaths::default();
    };
    if resolved_cd != canon_common {
        return ValidatedGitWorktreePaths::default();
    }

    // Invariant 6: `<gitdir>/gitdir` (regular non-symlink) resolves canonically to `<workspace>/.git`
    let back_gitdir_file = canon_gd.join("gitdir");
    if !is_regular_non_symlink_file(&back_gitdir_file) {
        return ValidatedGitWorktreePaths::default();
    }
    let Ok(bg_raw) = fs::read_to_string(&back_gitdir_file) else {
        return ValidatedGitWorktreePaths::default();
    };
    let bg_t = bg_raw.trim();
    if bg_t.is_empty() {
        return ValidatedGitWorktreePaths::default();
    }
    let bg_path = if Path::new(bg_t).is_absolute() {
        PathBuf::from(bg_t)
    } else {
        canon_gd.join(bg_t)
    };
    let Ok(resolved_bg) = fs::canonicalize(&bg_path) else {
        return ValidatedGitWorktreePaths::default();
    };
    if resolved_bg != canon_dot_git {
        return ValidatedGitWorktreePaths::default();
    }

    let mut dirs = vec![canon_gd];
    // L-7: Do NOT blanket-grant `<common>/info` (exposes main repo `info/exclude` & `info/attributes`!).
    for sub in ["objects", "refs", "logs"] {
        let p = canon_common.join(sub);
        if is_non_symlink_dir(&p)
            && !is_unsafe_git_root(&p, &canon_jeo_home, canon_user_home.as_deref())
        {
            if let Ok(cp) = fs::canonicalize(&p) {
                if cp == p && cp.starts_with(&canon_common) && !cp.starts_with(&canon_ws) {
                    dirs.push(cp);
                }
            }
        }
    }
    let mut info_refs_dirs = Vec::new();
    let info_p = canon_common.join("info");
    if is_non_symlink_dir(&info_p)
        && !is_unsafe_git_root(&info_p, &canon_jeo_home, canon_user_home.as_deref())
    {
        if let Ok(cp) = fs::canonicalize(&info_p) {
            if cp == info_p && cp.starts_with(&canon_common) && !cp.starts_with(&canon_ws) {
                info_refs_dirs.push(cp);
            }
        }
    }
    // L-1: Targeted literal files for `git pack-refs` / `git gc` inside validated `<common>`.
    let mut literal_files = Vec::new();
    for fname in [
        "HEAD.lock",
        "packed-refs",
        "packed-refs.lock",
        "packed-refs.new",
        "gc.pid",
        "gc.pid.lock",
        "gc.log",
        "gc.log.lock",
    ] {
        let p = canon_common.join(fname);
        if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        literal_files.push(p);
    }
    ValidatedGitWorktreePaths {
        dirs,
        literal_files,
        info_refs_dirs,
    }
}

/// Backward-compatible wrapper returning only validated directory grants.
pub fn detect_git_linked_worktree_write_paths(
    workspace: &Path,
    jeo_bot_home: &Path,
) -> Vec<PathBuf> {
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    detect_git_linked_worktree_grants(workspace, jeo_bot_home, user_home.as_deref()).dirs
}

fn validate_and_escape_sbpl_path(path: &Path) -> Result<String, SandboxError> {
    let s = path.to_string_lossy();
    if s.is_empty() || s.contains('\0') || s.contains('\n') || s.contains('\r') {
        return Err(SandboxError::InvalidPath {
            path: s.to_string(),
            reason: "path is empty or contains control characters".to_string(),
        });
    }
    Ok(s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn escape_sbpl_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        match ch {
            '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out
}

/// M-1: Pure lexical alias derivation (ZERO filesystem calls!).
/// Given an already-canonical path, inserts it plus its macOS `/var`/`/tmp`/`/etc` alias when
/// it starts with `/private/var`, `/private/tmp`, or `/private/etc` (and vice versa).
fn push_lexical_macos_aliases(out: &mut BTreeSet<PathBuf>, canon_path: &Path) {
    out.insert(canon_path.to_path_buf());
    #[cfg(target_os = "macos")]
    {
        for (real, legacy) in [
            ("/private/var", "/var"),
            ("/private/tmp", "/tmp"),
            ("/private/etc", "/etc"),
        ] {
            if let Ok(rest) = canon_path.strip_prefix(real) {
                let mut alias = PathBuf::from(legacy);
                alias.push(rest);
                out.insert(alias);
                return;
            }
            if let Ok(rest) = canon_path.strip_prefix(legacy) {
                let mut alias = PathBuf::from(real);
                alias.push(rest);
                out.insert(alias);
                return;
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_darwin_user_temp_dir() -> Option<PathBuf> {
    static DARWIN_T: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DARWIN_T
        .get_or_init(|| {
            let out = std::process::Command::new("/usr/bin/getconf")
                .arg("DARWIN_USER_TEMP_DIR")
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if raw.is_empty() {
                return None;
            }
            let p = PathBuf::from(raw);
            let canon = fs::canonicalize(&p).ok()?;
            if canon.starts_with("/private/var/folders/") && canon.is_dir() {
                Some(canon)
            } else {
                None
            }
        })
        .clone()
}

#[cfg(not(target_os = "macos"))]
fn macos_darwin_user_temp_dir() -> Option<PathBuf> {
    None
}

fn collect_existing_chrome_temp_entries(darwin_t: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(darwin_t) {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if name.contains("chrome") || name.contains("chromium") {
                out.push(ent.path());
            }
        }
    }
    out
}

const SECRET_DIR_SCAN_MAX_SYMLINKS: usize = 256;
const SECRET_DIR_SCAN_MAX_ENTRIES: usize = 4096;
const SECRET_DIR_SCAN_MAX_DEPTH: usize = 4;
const JEO_HOME_DYNAMIC_SECRET_CAP: usize = 256;

fn is_safe_secret_deny_dir(
    dir: &Path,
    user_home: Option<&Path>,
    workspace: &Path,
    temp_dir: &Path,
) -> bool {
    if matches!(
        dir.to_str(),
        Some("/")
            | Some("/private")
            | Some("/private/tmp")
            | Some("/private/var")
            | Some("/tmp")
            | Some("/var")
            | Some("/Users")
    ) {
        return false;
    }
    if user_home.is_some_and(|uh| dir == uh) {
        return false;
    }
    if workspace.starts_with(dir) || temp_dir.starts_with(dir) {
        return false;
    }
    true
}

fn check_workspace_outside_secret_dir(
    secret_dir: &Path,
    usual: &Path,
    workspace: &Path,
    temp_dir: &Path,
) -> Result<(), SandboxError> {
    if workspace.starts_with(secret_dir) {
        return Err(SandboxError::InvalidPath {
            path: workspace.display().to_string(),
            reason: format!(
                "workspace '{}' sits inside resolved secret directory '{}' (referenced by '{}'); move the workspace outside secret directories before running sandboxed",
                workspace.display(),
                secret_dir.display(),
                usual.display()
            ),
        });
    }
    if temp_dir.starts_with(secret_dir) {
        return Err(SandboxError::InvalidPath {
            path: temp_dir.display().to_string(),
            reason: format!(
                "temp directory '{}' sits inside resolved secret directory '{}' (referenced by '{}'); move temp_dir outside secret directories before running sandboxed",
                temp_dir.display(),
                secret_dir.display(),
                usual.display()
            ),
        });
    }
    Ok(())
}

fn add_secret_target_denies(
    target: &Path,
    usual: &Path,
    literals: &mut BTreeSet<PathBuf>,
    subpaths: &mut BTreeSet<PathBuf>,
    user_home: Option<&Path>,
    workspace: &Path,
    temp_dir: &Path,
) -> Result<(), SandboxError> {
    if target.is_dir() {
        check_workspace_outside_secret_dir(target, usual, workspace, temp_dir)?;
        if is_safe_secret_deny_dir(target, user_home, workspace, temp_dir) {
            push_lexical_macos_aliases(subpaths, target);
        }
    } else {
        push_lexical_macos_aliases(literals, target);
        push_lexical_macos_aliases(subpaths, target);
    }
    Ok(())
}

fn add_secret_file_denies(
    usual: &Path,
    literals: &mut BTreeSet<PathBuf>,
    subpaths: &mut BTreeSet<PathBuf>,
    user_home: Option<&Path>,
    workspace: &Path,
    temp_dir: &Path,
) -> Result<(), SandboxError> {
    push_lexical_macos_aliases(literals, usual);
    push_lexical_macos_aliases(subpaths, usual);
    if let Ok(canon) = fs::canonicalize(usual) {
        if canon != usual {
            add_secret_target_denies(
                &canon, usual, literals, subpaths, user_home, workspace, temp_dir,
            )?;
        }
    }
    Ok(())
}

#[cfg(unix)]
type DirVisitKey = (u64, u64);
#[cfg(not(unix))]
type DirVisitKey = PathBuf;

fn dir_visit_key(path: &Path) -> Option<DirVisitKey> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        fs::canonicalize(path).ok()
    }
}

fn dir_has_entries(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .is_some_and(|mut it| it.next().is_some())
}

fn walk_secret_dir_symlink_targets(
    root_usual: &Path,
    dir: &Path,
    depth: usize,
    entry_budget: &mut usize,
    symlink_budget: &mut usize,
    visited: &mut BTreeSet<DirVisitKey>,
    out: &mut Vec<PathBuf>,
) -> Result<(), SandboxError> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for ent in entries.flatten() {
        if *entry_budget == 0 {
            return Err(SandboxError::InvalidConfig(format!(
                "secret directory '{}' exceeds sandbox entry-scan cap ({} entries); clean up or relocate entries before running sandboxed",
                root_usual.display(),
                SECRET_DIR_SCAN_MAX_ENTRIES
            )));
        }
        *entry_budget -= 1;
        let path = ent.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if *symlink_budget == 0 {
                return Err(SandboxError::InvalidConfig(format!(
                    "secret directory '{}' exceeds sandbox symlink-traversal cap ({} symlinks); flatten or relocate symlinks before running sandboxed",
                    root_usual.display(),
                    SECRET_DIR_SCAN_MAX_SYMLINKS
                )));
            }
            *symlink_budget -= 1;
            if let Ok(target) = fs::canonicalize(&path) {
                let is_dir = fs::metadata(&target).is_ok_and(|m| m.is_dir());
                out.push(target.clone());
                if is_dir {
                    if let Some(key) = dir_visit_key(&target) {
                        if visited.contains(&key) {
                            continue;
                        }
                        if depth >= SECRET_DIR_SCAN_MAX_DEPTH {
                            return Err(SandboxError::InvalidConfig(format!(
                                "secret directory '{}' exceeds sandbox symlink-traversal depth cap ({}); flatten nested symlinks before running sandboxed",
                                root_usual.display(),
                                SECRET_DIR_SCAN_MAX_DEPTH
                            )));
                        }
                        visited.insert(key);
                        walk_secret_dir_symlink_targets(
                            root_usual,
                            &target,
                            depth + 1,
                            entry_budget,
                            symlink_budget,
                            visited,
                            out,
                        )?;
                    }
                }
            }
        } else if meta.is_dir() {
            if let Some(key) = dir_visit_key(&path) {
                if visited.contains(&key) {
                    continue;
                }
                if depth >= SECRET_DIR_SCAN_MAX_DEPTH {
                    if dir_has_entries(&path) {
                        return Err(SandboxError::InvalidConfig(format!(
                            "secret directory '{}' exceeds sandbox symlink-traversal depth cap ({}); flatten nested subdirectories before running sandboxed",
                            root_usual.display(),
                            SECRET_DIR_SCAN_MAX_DEPTH
                        )));
                    }
                    continue;
                }
                visited.insert(key);
                walk_secret_dir_symlink_targets(
                    root_usual,
                    &path,
                    depth + 1,
                    entry_budget,
                    symlink_budget,
                    visited,
                    out,
                )?;
            }
        }
    }
    Ok(())
}

fn collect_secret_dir_targets(usual: &Path) -> Result<Vec<PathBuf>, SandboxError> {
    let mut targets = Vec::new();
    let mut entry_budget = SECRET_DIR_SCAN_MAX_ENTRIES;
    let mut symlink_budget = SECRET_DIR_SCAN_MAX_SYMLINKS;
    let mut visited = BTreeSet::new();
    if let Some(key) = dir_visit_key(usual) {
        visited.insert(key);
    }
    let start_dir = fs::canonicalize(usual).unwrap_or_else(|_| usual.to_path_buf());
    if start_dir.is_dir() {
        walk_secret_dir_symlink_targets(
            usual,
            &start_dir,
            0,
            &mut entry_budget,
            &mut symlink_budget,
            &mut visited,
            &mut targets,
        )?;
    }
    Ok(targets)
}

fn add_secret_dir_denies(
    usual: &Path,
    literals: &mut BTreeSet<PathBuf>,
    subpaths: &mut BTreeSet<PathBuf>,
    user_home: Option<&Path>,
    workspace: &Path,
    temp_dir: &Path,
) -> Result<(), SandboxError> {
    push_lexical_macos_aliases(subpaths, usual);
    if fs::metadata(usual).is_ok_and(|m| m.is_dir()) {
        check_workspace_outside_secret_dir(usual, usual, workspace, temp_dir)?;
    }
    if let Ok(canon) = fs::canonicalize(usual) {
        if canon.is_dir() {
            check_workspace_outside_secret_dir(&canon, usual, workspace, temp_dir)?;
        }
        if canon != usual && is_safe_secret_deny_dir(&canon, user_home, workspace, temp_dir) {
            push_lexical_macos_aliases(subpaths, &canon);
        }
    }
    let targets = collect_secret_dir_targets(usual)?;
    for target in targets {
        add_secret_target_denies(
            &target, usual, literals, subpaths, user_home, workspace, temp_dir,
        )?;
    }
    Ok(())
}

fn is_dynamic_jeo_secret_name(name: &str) -> bool {
    name.starts_with("state.db")
        || name.starts_with("kg.db")
        || name.starts_with("vault.")
        || name.starts_with("activity")
}

/// Renders a macOS Seatbelt SBPL profile (passed inline via `sandbox-exec -p`, zero `.sb` files):
/// - H-1: Rejects symlinked workspaces and denies `file-write-unlink` / `file-write-create` on
///   the workspace & temp dir literals LAST so children cannot rename/unlink/swap them with symlinks.
/// - M-1: Emits `spec.validated_git_paths` directly WITHOUT re-canonicalizing (`refs` TOCTOU eliminated).
/// - M-2: Denies blanket local Unix sockets under BOTH `LoopbackOnly` and `Allow` (allowing only
///   run-scoped temp sockets + `mDNSResponder` under `Allow`).
/// - L-2: Narrows Chrome ProcessSingleton rules to exact 6-char dirs inside `DARWIN_USER_TEMP_DIR`
///   and explicitly denies every pre-existing Chrome/Chromium entry (protecting real user Chrome).
/// - Secret reads/writes (including backups like `state.db.*`, `kg.db.*`, `vault.*`, `activity.*`,
///   `spaces/*/browser-profile`, `.config/gh`, `.netrc`, `.npmrc`, `.pypirc`, `.docker/config.json`)
///   and Keychain Mach services are denied LAST (Seatbelt evaluates last-match-wins).
pub fn render_seatbelt_profile(spec: &SandboxSpec) -> Result<String, SandboxError> {
    // M-1 + L-1: Validate & resolve canonical paths ONCE; never re-canonicalize or call
    // `resolve_canonical_for_sandbox` again on `workspace`, `jeo_bot_home`, `user_home`, or `temp_dir`.
    let validated = validate_and_resolve_workspace_paths(
        &spec.workspace,
        &spec.jeo_bot_home,
        spec.user_home.as_deref(),
    )?;
    let canon_tmp = resolve_canonical_for_sandbox(&spec.temp_dir);

    let mut ws_variants = BTreeSet::new();
    push_lexical_macos_aliases(&mut ws_variants, &validated.workspace);
    let mut tmp_variants = BTreeSet::new();
    push_lexical_macos_aliases(&mut tmp_variants, &canon_tmp);

    let mut write_roots = BTreeSet::new();
    write_roots.extend(ws_variants.iter().cloned());
    write_roots.extend(tmp_variants.iter().cloned());
    for p in &spec.extra_write_allow {
        let cp = resolve_canonical_for_sandbox(p);
        push_lexical_macos_aliases(&mut write_roots, &cp);
    }
    let mut write_literals = BTreeSet::new();
    for p in &spec.extra_write_literal_files {
        let cp = resolve_canonical_for_sandbox(p);
        push_lexical_macos_aliases(&mut write_literals, &cp);
    }

    let mut sb = String::new();
    sb.push_str("(version 1)\n");
    sb.push_str("(allow default)\n");
    sb.push_str("(deny file-write* (subpath \"/\"))\n");

    let mut allow_write_clauses = vec![
        "(literal \"/dev/null\")".to_string(),
        "(literal \"/dev/zero\")".to_string(),
        "(literal \"/dev/tty\")".to_string(),
        "(literal \"/dev/dtracehelper\")".to_string(),
    ];
    for p in &write_roots {
        let esc = validate_and_escape_sbpl_path(p)?;
        allow_write_clauses.push(format!("(subpath \"{esc}\")"));
    }
    for p in &write_literals {
        let esc = validate_and_escape_sbpl_path(p)?;
        allow_write_clauses.push(format!("(literal \"{esc}\")"));
    }
    // M-1: Emit pre-validated canonical linked-worktree paths directly (ZERO canonicalize/read_link!).
    for p in &spec.validated_git_paths.dirs {
        let esc = validate_and_escape_sbpl_path(p)?;
        allow_write_clauses.push(format!("(subpath \"{esc}\")"));
    }
    for p in &spec.validated_git_paths.literal_files {
        let esc = validate_and_escape_sbpl_path(p)?;
        allow_write_clauses.push(format!("(literal \"{esc}\")"));
    }
    // L-7: Permit ONLY `<common>/info/refs` and its temp/lock siblings, NEVER `info/exclude` or `info/attributes`.
    for info_dir in &spec.validated_git_paths.info_refs_dirs {
        let esc_dir = validate_and_escape_sbpl_path(info_dir)?;
        let re_info = escape_sbpl_regex(esc_dir.trim_end_matches('/'));
        allow_write_clauses.push(format!("(regex #\"^{re_info}/refs([._-][^/]+)?$\")"));
    }
    sb.push_str("(allow file-write*\n");
    for clause in allow_write_clauses {
        sb.push_str("  ");
        sb.push_str(&clause);
        sb.push('\n');
    }
    sb.push_str(")\n");

    // Compute whether the sandbox workspace is a per-Space `browser-profile` dir so
    // headless Chrome/Chromium can create its macOS ProcessSingleton socket dir in
    // `DARWIN_USER_TEMP_DIR` while blocking `/private/tmp` & every pre-existing Chrome dir (`L-2`).
    let canon_ws = &validated.workspace;
    let canon_home = &validated.jeo_bot_home;
    let canon_spaces = canon_home.join("spaces");
    let ws_is_own_browser_profile = canon_ws.starts_with(&canon_spaces)
        && canon_ws.file_name().is_some_and(|n| n == "browser-profile")
        && canon_ws.parent().and_then(|p| p.parent()) == Some(canon_spaces.as_path());
    let darwin_temp = if ws_is_own_browser_profile {
        macos_darwin_user_temp_dir()
    } else {
        None
    };
    let existing_chrome_entries = darwin_temp
        .as_deref()
        .map(collect_existing_chrome_temp_entries)
        .unwrap_or_default();
    let chrome_re_prefix = darwin_temp.as_ref().map(|dt| {
        let esc_dt = escape_sbpl_regex(dt.to_string_lossy().trim_end_matches('/'));
        // Note: macOS SBPL regex engine rejects `[A-Za-z0-9_-]` and `{6}` with exit 65; 6x `[^/]` matches mkdtemp.
        format!(
            "^{esc_dt}/(\\.com\\.google\\.Chrome\\.|com\\.google\\.Chrome\\.|\\.org\\.chromium\\.Chromium\\.|org\\.chromium\\.Chromium\\.)[^/][^/][^/][^/][^/][^/]"
        )
    });

    let mut uds_variants = BTreeSet::new();
    if let Some(ref uds) = spec.uds_socket_allow {
        push_lexical_macos_aliases(&mut uds_variants, uds);
    }

    // M-2: Scoped egress + Unix socket policy (NO blanket local/remote unix-socket allows!).
    match spec.egress {
        SandboxEgressPolicy::Deny => {
            sb.push_str("(deny network-outbound)\n");
            if !uds_variants.is_empty() {
                sb.push_str("(allow network-outbound\n");
                for p in &uds_variants {
                    let esc = validate_and_escape_sbpl_path(p)?;
                    sb.push_str(&format!("  (remote unix-socket (literal \"{esc}\"))\n"));
                }
                sb.push_str(")\n");
            }
        }
        SandboxEgressPolicy::LoopbackOnly => {
            sb.push_str("(deny network-outbound)\n");
            sb.push_str("(allow network-outbound\n");
            sb.push_str("  (remote ip \"localhost:*\")\n");
            for p in &tmp_variants {
                let esc = validate_and_escape_sbpl_path(p)?;
                sb.push_str(&format!("  (remote unix-socket (subpath \"{esc}\"))\n"));
            }
            for p in &uds_variants {
                let esc = validate_and_escape_sbpl_path(p)?;
                sb.push_str(&format!("  (remote unix-socket (literal \"{esc}\"))\n"));
            }
            if ws_is_own_browser_profile {
                for p in &ws_variants {
                    let esc = validate_and_escape_sbpl_path(p)?;
                    sb.push_str(&format!("  (remote unix-socket (subpath \"{esc}\"))\n"));
                }
                if let Some(ref re) = chrome_re_prefix {
                    sb.push_str(&format!("  (remote unix-socket (regex #\"{re}/.*$\"))\n"));
                }
            }
            sb.push_str(")\n");
        }
        SandboxEgressPolicy::Allow => {
            sb.push_str("(deny network-outbound (remote unix-socket))\n");
            sb.push_str("(allow network-outbound\n");
            for p in &tmp_variants {
                let esc = validate_and_escape_sbpl_path(p)?;
                sb.push_str(&format!("  (remote unix-socket (subpath \"{esc}\"))\n"));
            }
            for p in &uds_variants {
                let esc = validate_and_escape_sbpl_path(p)?;
                sb.push_str(&format!("  (remote unix-socket (literal \"{esc}\"))\n"));
            }
            sb.push_str("  (remote unix-socket (literal \"/private/var/run/mDNSResponder\"))\n");
            sb.push_str("  (remote unix-socket (literal \"/var/run/mDNSResponder\"))\n");
            if ws_is_own_browser_profile {
                for p in &ws_variants {
                    let esc = validate_and_escape_sbpl_path(p)?;
                    sb.push_str(&format!("  (remote unix-socket (subpath \"{esc}\"))\n"));
                }
                if let Some(ref re) = chrome_re_prefix {
                    sb.push_str(&format!("  (remote unix-socket (regex #\"{re}/.*$\"))\n"));
                }
            }
            sb.push_str(")\n");
        }
    }

    if let Some(ref re) = chrome_re_prefix {
        sb.push_str(&format!(
            "(allow file-write*\n  (regex #\"{re}(/.*)?$\")\n)\n"
        ));
    }
    // L-4: Deny directory listing (`readdir`) on `DARWIN_USER_TEMP_DIR` for sandboxed browsers
    // so they cannot enumerate the random 6-char mkdtemp dir of a Chrome launched later.
    // Note: macOS Google Chrome unconditionally uses `confstr(_CS_DARWIN_USER_TEMP_DIR)` for
    // ProcessSingleton regardless of `--user-data-dir` length (even 26 bytes), `TMPDIR`, `HOME`,
    // or `CFFIXED_USER_HOME` (verified empirically on macOS arm64; rc=21 without this rule).
    if let Some(ref dt) = darwin_temp {
        let mut dt_variants = BTreeSet::new();
        push_lexical_macos_aliases(&mut dt_variants, dt);
        sb.push_str("(deny file-read-data\n");
        for p in &dt_variants {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (literal \"{esc}\")\n"));
        }
        sb.push_str(")\n");
    }

    // M5: Block macOS Keychain IPC services
    sb.push_str(
        "(deny mach-lookup\n  (global-name \"com.apple.SecurityServer\")\n  (global-name \"com.apple.securityd\")\n  (global-name \"com.apple.security.agent\")\n  (global-name \"com.apple.security.agent.login\")\n  (global-name \"com.apple.securityd.xpc\")\n)\n",
    );

    // Secret denials placed LAST so they override `(allow default)` and any overlapping write root.
    // Pass 7 M-1: Resolve ONLY secret entries (additive denials only; workspace `allow` rules stay
    // 100% single-resolution lexical so launch-race safety is preserved) so symlinked user secrets,
    // symlinked files inside secret directories, and symlinked `$JEO_BOT_HOME` secrets are denied
    // at BOTH their usual path AND their real target path (e.g. `~/dotfiles/...`).
    let mut secret_literals = BTreeSet::new();
    let mut secret_subpaths = BTreeSet::new();
    let mut home_variants = BTreeSet::new();
    push_lexical_macos_aliases(&mut home_variants, &validated.jeo_bot_home);
    let user_home_ref = validated.user_home.as_deref();

    for hv in &home_variants {
        for file in JEO_BOT_HOME_SECRET_FILES {
            add_secret_file_denies(
                &hv.join(file),
                &mut secret_literals,
                &mut secret_subpaths,
                user_home_ref,
                &validated.workspace,
                &canon_tmp,
            )?;
        }
    }
    if spec.jeo_bot_home != validated.jeo_bot_home {
        for file in JEO_BOT_HOME_SECRET_FILES {
            add_secret_file_denies(
                &spec.jeo_bot_home.join(file),
                &mut secret_literals,
                &mut secret_subpaths,
                user_home_ref,
                &validated.workspace,
                &canon_tmp,
            )?;
        }
    }
    if let Ok(entries) = fs::read_dir(&validated.jeo_bot_home) {
        let mut matched_dynamic = 0usize;
        for ent in entries.flatten() {
            let fname = ent.file_name();
            if !is_dynamic_jeo_secret_name(&fname.to_string_lossy()) {
                continue;
            }
            matched_dynamic += 1;
            if matched_dynamic > JEO_HOME_DYNAMIC_SECRET_CAP {
                return Err(SandboxError::InvalidConfig(format!(
                    "JEO_BOT_HOME '{}' has more than {} dynamic secret entries matching state.db*/kg.db*/vault.*/activity*; clean up stale backups before running sandboxed",
                    validated.jeo_bot_home.display(),
                    JEO_HOME_DYNAMIC_SECRET_CAP
                )));
            }
            let p = ent.path();
            if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                add_secret_file_denies(
                    &p,
                    &mut secret_literals,
                    &mut secret_subpaths,
                    user_home_ref,
                    &validated.workspace,
                    &canon_tmp,
                )?;
            }
        }
    }
    if let Some(home) = user_home_ref {
        let mut user_home_variants = BTreeSet::new();
        push_lexical_macos_aliases(&mut user_home_variants, home);
        for dir in USER_HOME_SECRET_DIRS {
            for uhv in &user_home_variants {
                push_lexical_macos_aliases(&mut secret_subpaths, &uhv.join(dir));
            }
            add_secret_dir_denies(
                &home.join(dir),
                &mut secret_literals,
                &mut secret_subpaths,
                user_home_ref,
                &validated.workspace,
                &canon_tmp,
            )?;
        }
        for file in USER_HOME_SECRET_FILES {
            for uhv in &user_home_variants {
                add_secret_file_denies(
                    &uhv.join(file),
                    &mut secret_literals,
                    &mut secret_subpaths,
                    user_home_ref,
                    &validated.workspace,
                    &canon_tmp,
                )?;
            }
        }
    }

    sb.push_str("(deny file-read* file-write*\n");
    for p in &secret_literals {
        let esc = validate_and_escape_sbpl_path(p)?;
        sb.push_str(&format!("  (literal \"{esc}\")\n"));
    }
    for p in &secret_subpaths {
        let esc = validate_and_escape_sbpl_path(p)?;
        sb.push_str(&format!("  (subpath \"{esc}\")\n"));
    }
    for hv in &home_variants {
        let hv_str = hv.to_string_lossy();
        if hv_str.is_empty()
            || hv_str.contains('\0')
            || hv_str.contains('\n')
            || hv_str.contains('\r')
        {
            return Err(SandboxError::InvalidPath {
                path: hv_str.to_string(),
                reason: "invalid JEO_BOT_HOME path".to_string(),
            });
        }
        let re_base = escape_sbpl_regex(hv_str.trim_end_matches('/'));
        sb.push_str(&format!(
            "  (subpath \"{esc_hv}\")\n",
            esc_hv = validate_and_escape_sbpl_path(hv)?
        ));
        sb.push_str(&format!("  (regex #\"^{re_base}/state\\.db.*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/kg\\.db.*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/vault\\..*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/activity.*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/backups(/.*)?$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/telemetry(/.*)?$\")\n"));
        sb.push_str(&format!(
            "  (regex #\"^{re_base}/spaces/[^/]+/files(/.*)?$\")\n"
        ));
        sb.push_str(&format!(
            "  (regex #\"^{re_base}/spaces/[^/]+/browser-profile(/.*)?$\")\n"
        ));
    }
    sb.push_str(")\n");

    // L-2: Explicitly deny every pre-existing Chrome/Chromium entry in `DARWIN_USER_TEMP_DIR`
    // (both filesystem and unix-socket access) so a sandboxed browser can never touch user Chrome!
    if !existing_chrome_entries.is_empty() {
        let mut deny_chrome = BTreeSet::new();
        for p in &existing_chrome_entries {
            push_lexical_macos_aliases(&mut deny_chrome, p);
        }
        sb.push_str("(deny file-read* file-write*\n");
        for p in &deny_chrome {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (subpath \"{esc}\")\n"));
        }
        sb.push_str(")\n");
        sb.push_str("(deny network-outbound\n");
        for p in &deny_chrome {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (remote unix-socket (subpath \"{esc}\"))\n"));
        }
        sb.push_str(")\n");
    }

    // When running headless Chrome/Chromium with its own per-Space `browser-profile`
    // as the workspace, re-allow ONLY that exact directory after the cross-space deny
    // (last-match-wins in SBPL) while keeping all other spaces' profiles & secret files denied.
    if ws_is_own_browser_profile {
        sb.push_str("(allow file-read* file-write*\n");
        for p in &ws_variants {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (subpath \"{esc}\")\n"));
        }
        sb.push_str(")\n");
    } else if validated.workspace.starts_with(&validated.jeo_bot_home) {
        // Defense-in-depth (R2-L3): re-allow ONLY explicitly permitted workspace subtrees.
        if is_allowed_workspace_inside_jeo_home(&validated.workspace, &validated.jeo_bot_home) {
            sb.push_str("(allow file-read* file-write*\n");
            for p in &ws_variants {
                let esc = validate_and_escape_sbpl_path(p)?;
                sb.push_str(&format!("  (subpath \"{esc}\")\n"));
            }
            sb.push_str(")\n");
        }
    }
    if canon_tmp.starts_with(&validated.jeo_bot_home) {
        sb.push_str("(allow file-read* file-write*\n");
        for p in &tmp_variants {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (subpath \"{esc}\")\n"));
        }
        sb.push_str(")\n");
    }
    // H-2: Re-allow exact literal UDS socket path ONLY (metadata/write-data for connect(2),
    // never parent directory listing or sibling reads) when socket lives inside JEO_BOT_HOME.
    if !uds_variants.is_empty() {
        sb.push_str("(allow file-read-metadata file-write-data\n");
        for p in &uds_variants {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (literal \"{esc}\")\n"));
        }
        sb.push_str(")\n");
    }

    // H-1: Placed VERY LAST (after all file-write* allow blocks): forbid renaming/unlinking
    // or re-creating the workspace directory or per-run temp dir itself so a sandboxed child
    // can NEVER replace `<ws>` with a symlink while files/subdirs inside `<ws>/*` stay writable.
    let mut protected_dirs = BTreeSet::new();
    protected_dirs.extend(ws_variants);
    protected_dirs.extend(tmp_variants);
    sb.push_str("(deny file-write-unlink\n");
    for p in &protected_dirs {
        let esc = validate_and_escape_sbpl_path(p)?;
        sb.push_str(&format!("  (literal \"{esc}\")\n"));
    }
    sb.push_str(")\n");
    sb.push_str("(deny file-write-create\n");
    for p in &protected_dirs {
        let esc = validate_and_escape_sbpl_path(p)?;
        sb.push_str(&format!("  (literal \"{esc}\")\n"));
    }
    sb.push_str(")\n");
    Ok(sb)
}

fn collect_existing_jeo_secret_files_and_profiles(jeo_home: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files = Vec::new();
    let mut masked_dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(jeo_home) {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            let p = ent.path();
            let is_secret = name.starts_with("state.db")
                || name.starts_with("kg.db")
                || name.starts_with("vault.")
                || name.starts_with("activity")
                || matches!(
                    name.as_str(),
                    "credentials.json"
                        | "accounts.json"
                        | "router.json"
                        | "webhook-secrets.json"
                        | "webhook-secrets.lock"
                        | "daemon.token"
                );
            if is_secret && p.is_file() {
                files.push(p);
            } else if matches!(name.as_str(), "backups" | "telemetry") && p.is_dir() {
                masked_dirs.push(p);
            }
        }
    }
    let spaces_dir = jeo_home.join("spaces");
    if let Ok(spaces) = fs::read_dir(&spaces_dir) {
        for sp in spaces.flatten() {
            let bp = sp.path().join("browser-profile");
            if bp.is_dir() {
                masked_dirs.push(bp);
            }
            let fp = sp.path().join("files");
            if fp.is_dir() {
                masked_dirs.push(fp);
            }
        }
    }
    (files, masked_dirs)
}

/// Builds safe Linux `bubblewrap` (`bwrap`) CLI arguments isolating PID, `/tmp`, secrets,
/// and network (`--unshare-net` for both `Deny` AND `LoopbackOnly`, M9).
pub fn build_bwrap_args(spec: &SandboxSpec) -> Result<Vec<String>, SandboxError> {
    let validated = validate_and_resolve_workspace_paths(
        &spec.workspace,
        &spec.jeo_bot_home,
        spec.user_home.as_deref(),
    )?;
    let ws = validated.workspace;
    let tmp = resolve_canonical_for_sandbox(&spec.temp_dir);
    let jeo_home = validated.jeo_bot_home;
    let _ = validate_and_escape_sbpl_path(&ws)?;
    let _ = validate_and_escape_sbpl_path(&tmp)?;

    let mut args = vec![
        "--unshare-pid".to_string(),
        "--die-with-parent".to_string(),
        "--new-session".to_string(),
    ];
    // M9: LoopbackOnly also unshares network (requires an explicit loopback proxy if localhost access is needed).
    if matches!(
        spec.egress,
        SandboxEgressPolicy::Deny | SandboxEgressPolicy::LoopbackOnly
    ) {
        args.push("--unshare-net".to_string());
    }
    for sys in ["/usr", "/bin", "/lib", "/lib64", "/etc"] {
        if Path::new(sys).exists() {
            args.push("--ro-bind".to_string());
            args.push(sys.to_string());
            args.push(sys.to_string());
        }
    }
    args.extend([
        "--proc".to_string(),
        "/proc".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
    ]);

    let ws_inside_home = ws.starts_with(&jeo_home);
    let tmp_inside_home = tmp.starts_with(&jeo_home);
    // M9: Only blanket-mask `$JEO_BOT_HOME` BEFORE workspace binds when neither workspace nor tmp lives inside it.
    if jeo_home.exists() && !ws_inside_home && !tmp_inside_home {
        let s = jeo_home.to_string_lossy().to_string();
        args.extend(["--tmpfs".to_string(), s]);
    }

    args.extend([
        "--bind".to_string(),
        ws.to_string_lossy().to_string(),
        ws.to_string_lossy().to_string(),
        "--bind".to_string(),
        tmp.to_string_lossy().to_string(),
        tmp.to_string_lossy().to_string(),
    ]);
    for p in &spec.extra_write_allow {
        let cp = resolve_canonical_for_sandbox(p);
        let s = cp.to_string_lossy().to_string();
        args.extend(["--bind".to_string(), s.clone(), s]);
    }
    for p in &spec.extra_write_literal_files {
        let cp = resolve_canonical_for_sandbox(p);
        if cp.exists() {
            let s = cp.to_string_lossy().to_string();
            args.extend(["--bind".to_string(), s.clone(), s]);
        }
    }
    // M-1: Emit pre-validated canonical linked-worktree paths directly (ZERO canonicalize/read_link!).
    for p in &spec.validated_git_paths.dirs {
        let s = p.to_string_lossy().to_string();
        args.extend(["--bind".to_string(), s.clone(), s]);
    }
    for p in &spec.validated_git_paths.literal_files {
        if p.exists() {
            let s = p.to_string_lossy().to_string();
            args.extend(["--bind".to_string(), s.clone(), s]);
        }
    }
    // L-7: Never blanket-bind `<common>/info`; bind only regular non-symlink `info/refs` if present.
    for info_dir in &spec.validated_git_paths.info_refs_dirs {
        let refs_file = info_dir.join("refs");
        if is_regular_non_symlink_file(&refs_file) {
            let s = refs_file.to_string_lossy().to_string();
            args.extend(["--bind".to_string(), s.clone(), s]);
        }
    }

    // When workspace/tmp lives inside `$JEO_BOT_HOME`, hide each secret file/browser-profile explicitly.
    if jeo_home.exists() && (ws_inside_home || tmp_inside_home) {
        let (sec_files, prof_dirs) = collect_existing_jeo_secret_files_and_profiles(&jeo_home);
        for f in sec_files {
            args.extend([
                "--ro-bind".to_string(),
                "/dev/null".to_string(),
                f.to_string_lossy().to_string(),
            ]);
        }
        for d in prof_dirs {
            let cd = resolve_canonical_for_sandbox(&d);
            if cd == ws {
                continue;
            }
            args.extend(["--tmpfs".to_string(), d.to_string_lossy().to_string()]);
        }
    }
    // Pass 7 M-1 / R7-L1: Also mask canonical targets of symlinked `$JEO_BOT_HOME` secrets
    // (filtering names BEFORE counting the cap) resolving outside `jeo_home`.
    for file in JEO_BOT_HOME_SECRET_FILES {
        let usual = jeo_home.join(file);
        if fs::symlink_metadata(&usual).is_ok_and(|m| m.file_type().is_symlink()) {
            if let Ok(canon) = fs::canonicalize(&usual) {
                if canon.is_file()
                    && canon != ws
                    && !ws.starts_with(&canon)
                    && !tmp.starts_with(&canon)
                    && !canon.starts_with(&jeo_home)
                {
                    args.extend([
                        "--ro-bind".to_string(),
                        "/dev/null".to_string(),
                        canon.to_string_lossy().to_string(),
                    ]);
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir(&jeo_home) {
        let mut matched_dynamic = 0usize;
        for ent in entries.flatten() {
            let fname = ent.file_name();
            if !is_dynamic_jeo_secret_name(&fname.to_string_lossy()) {
                continue;
            }
            matched_dynamic += 1;
            if matched_dynamic > JEO_HOME_DYNAMIC_SECRET_CAP {
                return Err(SandboxError::InvalidConfig(format!(
                    "JEO_BOT_HOME '{}' has more than {} dynamic secret entries matching state.db*/kg.db*/vault.*/activity*; clean up stale backups before running sandboxed",
                    jeo_home.display(),
                    JEO_HOME_DYNAMIC_SECRET_CAP
                )));
            }
            let p = ent.path();
            if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                if let Ok(canon) = fs::canonicalize(&p) {
                    if canon.is_file()
                        && canon != ws
                        && !ws.starts_with(&canon)
                        && !tmp.starts_with(&canon)
                        && !canon.starts_with(&jeo_home)
                    {
                        args.extend([
                            "--ro-bind".to_string(),
                            "/dev/null".to_string(),
                            canon.to_string_lossy().to_string(),
                        ]);
                    }
                }
            }
        }
    }

    if let Some(ref home) = spec.user_home {
        for dir in USER_HOME_SECRET_DIRS {
            let usual = home.join(dir);
            let p = resolve_canonical_for_sandbox(&usual);
            if p.exists() {
                if p.is_dir() {
                    check_workspace_outside_secret_dir(&p, &usual, &ws, &tmp)?;
                }
                if is_safe_secret_deny_dir(&p, Some(home.as_path()), &ws, &tmp) {
                    args.extend(["--tmpfs".to_string(), p.to_string_lossy().to_string()]);
                }
            }
            let nested_targets = collect_secret_dir_targets(&usual)?;
            for target in nested_targets {
                if target.is_dir() {
                    check_workspace_outside_secret_dir(&target, &usual, &ws, &tmp)?;
                    if is_safe_secret_deny_dir(&target, Some(home.as_path()), &ws, &tmp) {
                        args.extend(["--tmpfs".to_string(), target.to_string_lossy().to_string()]);
                    }
                } else if target.is_file()
                    && target != ws
                    && !ws.starts_with(&target)
                    && !tmp.starts_with(&target)
                {
                    args.extend([
                        "--ro-bind".to_string(),
                        "/dev/null".to_string(),
                        target.to_string_lossy().to_string(),
                    ]);
                }
            }
        }
        for file in USER_HOME_SECRET_FILES {
            let p = resolve_canonical_for_sandbox(&home.join(file));
            if p.is_file() {
                args.extend([
                    "--ro-bind".to_string(),
                    "/dev/null".to_string(),
                    p.to_string_lossy().to_string(),
                ]);
            }
        }
    }
    // H-3: Bind explicit UDS socket path AFTER `--tmpfs $JEO_BOT_HOME` and secret masking
    // so Linux bubblewrap cells can reach `jeo-host.sock` while `$JEO_BOT_HOME` stays masked.
    if let Some(ref uds) = spec.uds_socket_allow {
        let canon_uds = resolve_canonical_for_sandbox(uds);
        let _ = validate_and_escape_sbpl_path(&canon_uds)?;
        if canon_uds.starts_with(&jeo_home) {
            if let Some(parent) = canon_uds.parent() {
                let mut rel_dirs = Vec::new();
                let mut cur = parent;
                while cur != jeo_home && cur.starts_with(&jeo_home) {
                    rel_dirs.push(cur.to_path_buf());
                    match cur.parent() {
                        Some(p) => cur = p,
                        None => break,
                    }
                }
                rel_dirs.reverse();
                for d in rel_dirs {
                    args.extend(["--dir".to_string(), d.to_string_lossy().to_string()]);
                }
            }
        }
        let s = canon_uds.to_string_lossy().to_string();
        args.extend(["--bind".to_string(), s.clone(), s]);
    }
    args.push("--".to_string());
    Ok(args)
}

pub fn detect_sandbox_driver(
    binary_override: Option<&Path>,
) -> (SandboxDriverKind, Option<PathBuf>) {
    if let Some(p) = binary_override {
        if p.is_file() {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let kind = if name.contains("bwrap") {
                SandboxDriverKind::Bubblewrap
            } else if name.contains("sandbox-exec") {
                SandboxDriverKind::Seatbelt
            } else {
                SandboxDriverKind::None
            };
            return (kind, Some(p.to_path_buf()));
        }
        return (SandboxDriverKind::None, None);
    }

    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from("/usr/bin/sandbox-exec");
        if p.is_file() {
            return (SandboxDriverKind::Seatbelt, Some(p));
        }
    }
    #[cfg(target_os = "linux")]
    {
        for candidate in ["/usr/bin/bwrap", "/bin/bwrap"] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return (SandboxDriverKind::Bubblewrap, Some(p));
            }
        }
    }
    (SandboxDriverKind::None, None)
}

pub fn plan_sandbox_execution(
    spec: &SandboxSpec,
    binary_override: Option<&Path>,
) -> Result<SandboxPlan, SandboxError> {
    if spec.mode == SandboxMode::Off {
        return Ok(SandboxPlan {
            driver: SandboxDriverKind::None,
            binary: None,
            profile_content: None,
            args_prefix: Vec::new(),
            enforced: false,
            warning: Some("sandbox mode is off; child executes with host UID privileges".into()),
        });
    }

    let (driver, binary) = detect_sandbox_driver(binary_override);
    match (driver, binary) {
        (SandboxDriverKind::Seatbelt, Some(bin)) => {
            let profile = render_seatbelt_profile(spec)?;
            Ok(SandboxPlan {
                driver: SandboxDriverKind::Seatbelt,
                binary: Some(bin),
                profile_content: Some(profile),
                args_prefix: Vec::new(),
                enforced: spec.mode != SandboxMode::Advisory,
                warning: (spec.mode == SandboxMode::Advisory)
                    .then(|| "sandbox mode is advisory; profile generated for inspection".into()),
            })
        }
        (SandboxDriverKind::Bubblewrap, Some(bin)) => {
            let args_prefix = build_bwrap_args(spec)?;
            Ok(SandboxPlan {
                driver: SandboxDriverKind::Bubblewrap,
                binary: Some(bin),
                profile_content: None,
                args_prefix,
                enforced: spec.mode != SandboxMode::Advisory,
                warning: (spec.mode == SandboxMode::Advisory).then(|| {
                    "sandbox mode is advisory; bwrap args generated for inspection".into()
                }),
            })
        }
        _ => {
            if spec.mode == SandboxMode::Enforce {
                return Err(SandboxError::DriverUnavailable {
                    os: std::env::consts::OS.to_string(),
                    reason: "neither sandbox-exec nor bwrap binary was found".to_string(),
                });
            }
            Ok(SandboxPlan {
                driver: SandboxDriverKind::None,
                binary: None,
                profile_content: None,
                args_prefix: Vec::new(),
                enforced: false,
                warning: Some("no OS sandbox driver available; running unsandboxed".to_string()),
            })
        }
    }
}

/// M10: Reports ACTUAL runtime sandbox posture honestly. Optional `preview_mode`/`preview_egress`
/// query params are reported separately and NEVER inflate `active_driver` or `enforced_controls`.
pub fn build_security_posture(
    runtime_mode: SandboxMode,
    runtime_egress: SandboxEgressPolicy,
    preview_mode: Option<SandboxMode>,
    preview_egress: Option<SandboxEgressPolicy>,
    env_config_error: Option<String>,
    binary_override: Option<&Path>,
) -> SecurityPostureReport {
    let (detected_driver, driver_bin) = detect_sandbox_driver(binary_override);
    let active_driver = if runtime_mode == SandboxMode::Off || runtime_mode == SandboxMode::Advisory
    {
        SandboxDriverKind::None
    } else {
        detected_driver
    };

    let enforced_controls = vec![
        SecurityControlEntry {
            control: "Rust memory safety".into(),
            enforcement: "enforced".into(),
            layer: "compiler".into(),
            detail: "12/12 workspace crates declare #![forbid(unsafe_code)]".into(),
        },
        SecurityControlEntry {
            control: "OS child sandbox".into(),
            enforcement: if active_driver != SandboxDriverKind::None {
                "enforced".into()
            } else {
                "optional_disabled".into()
            },
            layer: active_driver.as_str().into(),
            detail: match active_driver {
                SandboxDriverKind::Seatbelt => {
                    "macOS Seatbelt sandbox-exec -p (inline profile, per-run temp dir, Keychain Mach-lookup denied) isolates workers, hooks, Look-Around, automations, MCP stdio, plugins, and headless browser".into()
                }
                SandboxDriverKind::Bubblewrap => {
                    "Linux bubblewrap isolates PID, /tmp, masked secret files, and --unshare-net for deny/loopback_only (not executed on macOS host)".into()
                }
                SandboxDriverKind::None => {
                    "No active runtime OS sandbox (set JEO_BOT_SANDBOX_MODE=auto|enforce; invalid values fail closed)".into()
                }
            },
        },
        SecurityControlEntry {
            control: "hatch-safety Layer 1 + Sentinel Approvals".into(),
            enforcement: "enforced".into(),
            layer: "policy + sqlite".into(),
            detail: "Screens webhook/connector/MCP/browser ingress, binds approvals to (category, action, resource_digest, bot_slug, space_slug, session_id), gates worker/connector/MCP/coding/browser side effects, and enforces per-turn canary leak scanning".into(),
        },
        SecurityControlEntry {
            control: "Encrypted credential vault".into(),
            enforcement: "enforced".into(),
            layer: "vault.enc 0600".into(),
            detail: "HKDF-SHA256 + ChaCha20 + HMAC-SHA256 Encrypt-then-MAC (PBKDF2 100k passphrase derivation, 0600 mode check, PID/age stale-lock recovery); zero raw secrets in SQLite/logs".into(),
        },
        SecurityControlEntry {
            control: "HMAC-chained activity log + external head".into(),
            enforcement: "enforced".into(),
            layer: "sqlite v11 + activity-head.json".into(),
            detail: "Length-prefixed HMAC-SHA256 chain keyed by activity.key (0600) with authenticated external head/count checkpoint detects edits, NULL swaps, tail deletion, truncation, full wipe, and forged appends".into(),
        },
        SecurityControlEntry {
            control: "Look-Around read-only git isolation".into(),
            enforcement: "enforced".into(),
            layer: "process env".into(),
            detail: "Fails closed on non-UTF-8 keys, 256 KiB cap, or timeout; blanks gpg.x509.program, filter.*, required=false; sets GIT_NO_LAZY_FETCH=1, GIT_ALLOW_PROTOCOL='', and -c protocol.allow=never".into(),
        },
        SecurityControlEntry {
            control: "Browser SSRF proxy & credential handoff".into(),
            enforcement: "enforced".into(),
            layer: "policy + proxy".into(),
            detail: "Blocks private/reserved/NAT64/6to4/Teredo/IPv4-compat/hex-octal-decimal/file://, pins resolved SocketAddr for HTTP, routes headless Chrome through filtering loopback proxy with env_clear/timeout/PGID kill/mock keychain, and refuses allow_loopback_for_test on HTTP API".into(),
        },
    ];

    let prompt_instructed_controls = vec![
        SecurityControlEntry {
            control: "SOUL.md ## Never rules".into(),
            enforcement: "prompt_instructed".into(),
            layer: "system prompt".into(),
            detail: "Behavioral guidance to the model; not a kernel or SQLite security boundary".into(),
        },
        SecurityControlEntry {
            control: "Google draft-first etiquette".into(),
            enforcement: "prompt_instructed".into(),
            layer: "skill/prompt".into(),
            detail: "Model instructions complement server-side google_enabled and connector ACL checks".into(),
        },
        SecurityControlEntry {
            control: "Formal Rattle proofs".into(),
            enforcement: "static_parity_only".into(),
            layer: "ci script".into(),
            detail: format!(
                "Pinned commit {RATTLE_UPSTREAM_COMMIT}; rattleCompilerExecuted: false on macOS arm64 (x86-64 Linux + Bazel required)"
            ),
        },
    ];

    SecurityPostureReport {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        sandbox_mode: runtime_mode,
        runtime_sandbox_mode: runtime_mode,
        runtime_egress_mode: runtime_egress,
        preview_mode,
        preview_egress,
        env_config_error,
        active_driver,
        driver_binary: driver_bin.as_ref().map(|p| p.to_string_lossy().to_string()),
        driver_available: driver_bin.is_some(),
        egress_mode: runtime_egress,
        forbid_unsafe_code: true,
        rattle_compiler_executed: false,
        rattle_note: format!(
            "Static parity checked against commit {RATTLE_UPSTREAM_COMMIT}; rattleCompilerExecuted: false (requires x86-64 Linux + Bazel)."
        ),
        enforced_controls,
        prompt_instructed_controls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seatbelt_profile_places_secret_denies_last_and_blocks_backups_and_mach() {
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::LoopbackOnly,
            workspace: PathBuf::from("/tmp/jeo-ws-test"),
            temp_dir: PathBuf::from("/tmp/jeo-tmp-test"),
            jeo_bot_home: PathBuf::from("/tmp/jeo-home-test"),
            user_home: Some(PathBuf::from("/Users/example")),
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let allow_pos = sb.find("(allow file-write*").unwrap();
        let deny_secret_pos = sb.find("(deny file-read* file-write*").unwrap();
        let deny_unlink_pos = sb.find("(deny file-write-unlink").unwrap();
        let deny_create_pos = sb.find("(deny file-write-create").unwrap();
        assert!(deny_secret_pos > allow_pos, "secret denies must be LAST");
        assert!(
            deny_unlink_pos > deny_secret_pos,
            "H-1 unlink deny must be at end"
        );
        assert!(
            deny_create_pos > deny_unlink_pos,
            "H-1 create deny must be at end"
        );
        assert!(sb.contains("credentials.json"));
        assert!(sb.contains("state\\.db.*"));
        assert!(sb.contains("vault\\..*"));
        assert!(sb.contains("browser-profile"));
        assert!(sb.contains(".config/gh"));
        assert!(sb.contains(".netrc"));
        assert!(sb.contains("com.apple.SecurityServer"));
        assert!(sb.contains("(remote ip \"localhost:*\")"));
        assert!(
            !sb.contains("(remote unix-socket))"),
            "M-2: must not blanket-allow all unix sockets"
        );
    }

    #[test]
    fn workspace_containing_jeo_bot_home_is_rejected() {
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: PathBuf::from("/tmp/jeo-parent"),
            temp_dir: PathBuf::from("/tmp/jeo-tmp"),
            jeo_bot_home: PathBuf::from("/tmp/jeo-parent/home"),
            user_home: None,
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        assert!(matches!(
            render_seatbelt_profile(&spec),
            Err(SandboxError::InvalidPath { .. })
        ));
        assert!(matches!(
            build_bwrap_args(&spec),
            Err(SandboxError::InvalidPath { .. })
        ));
    }

    #[test]
    fn enforce_mode_fails_closed_when_driver_missing() {
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: PathBuf::from("/tmp/ws"),
            temp_dir: PathBuf::from("/tmp/t"),
            jeo_bot_home: PathBuf::from("/tmp/h"),
            user_home: None,
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let err = plan_sandbox_execution(&spec, Some(Path::new("/nonexistent/sandbox-exec")))
            .unwrap_err();
        assert!(matches!(err, SandboxError::DriverUnavailable { .. }));
    }

    #[test]
    fn bwrap_args_unshare_net_for_loopback_and_order_binds_safely() {
        let base = std::env::temp_dir().join(format!("jeo-bwrap-test-{}", std::process::id()));
        let ws = base.join("ws");
        let tmp = base.join("t");
        let home = base.join("h");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&tmp).unwrap();
        fs::create_dir_all(&home).unwrap();
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::LoopbackOnly,
            workspace: ws.clone(),
            temp_dir: tmp.clone(),
            jeo_bot_home: home.clone(),
            user_home: None,
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let args = build_bwrap_args(&spec).unwrap();
        let _ = fs::remove_dir_all(&base);
        assert!(args.contains(&"--unshare-pid".to_string()));
        assert!(args.contains(&"--die-with-parent".to_string()));
        assert!(args.contains(&"--unshare-net".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("--"));
        let tmpfs_pos = args
            .windows(2)
            .position(|w| w[0] == "--tmpfs" && w[1].ends_with("/h"))
            .unwrap();
        let bind_ws_pos = args
            .windows(2)
            .position(|w| w[0] == "--bind" && w[1].ends_with("/ws"))
            .unwrap();
        assert!(tmpfs_pos < bind_ws_pos, "tmpfs must precede workspace bind");
    }

    #[test]
    fn security_posture_keeps_preview_separate_from_runtime() {
        let rep = build_security_posture(
            SandboxMode::Off,
            SandboxEgressPolicy::LoopbackOnly,
            Some(SandboxMode::Enforce),
            Some(SandboxEgressPolicy::Deny),
            None,
            None,
        );
        assert_eq!(rep.runtime_sandbox_mode, SandboxMode::Off);
        assert_eq!(rep.active_driver, SandboxDriverKind::None);
        assert_eq!(rep.preview_mode, Some(SandboxMode::Enforce));
        assert_eq!(rep.preview_egress, Some(SandboxEgressPolicy::Deny));
        assert!(!rep.rattle_compiler_executed);
    }

    #[test]
    fn browser_profile_allows_only_its_own_dir_in_seatbelt_and_bwrap() {
        let base = std::env::temp_dir().join(format!("jeo-bp-sb-test-{}", std::process::id()));
        let home = base.join("home");
        let own_bp = home.join("spaces").join("alpha").join("browser-profile");
        let other_bp = home.join("spaces").join("beta").join("browser-profile");
        let tmp = base.join("tmp");
        fs::create_dir_all(&own_bp).unwrap();
        fs::create_dir_all(&other_bp).unwrap();
        fs::create_dir_all(&tmp).unwrap();
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::LoopbackOnly,
            workspace: own_bp.clone(),
            temp_dir: tmp,
            jeo_bot_home: home.clone(),
            user_home: None,
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let canon_own = resolve_canonical_for_sandbox(&own_bp);
        let deny_block_idx = sb
            .find("(deny file-read* file-write*")
            .expect("must emit secret deny block");
        if cfg!(target_os = "macos") {
            let chrome_sock_idx = sb
                .find(".org\\.chromium\\.Chromium\\.")
                .expect("own browser-profile must allow Chrome ProcessSingleton socket dir");
            assert!(
                chrome_sock_idx < deny_block_idx,
                "Chrome ProcessSingleton allowance must precede final secret deny block:\n{sb}"
            );
            assert!(
                !sb.contains("^/private/tmp/(\\.com\\.google\\.Chrome\\."),
                "L-2: must NOT allow shared /private/tmp Chrome wildcard"
            );
            assert!(
                !sb.contains("^/private/var/folders/[^/]+/[^/]+/T/"),
                "L-2: must NOT allow wildcard across all users' var/folders temp dirs"
            );
        }
        let deny_idx = sb
            .find("spaces/[^/]+/browser-profile")
            .expect("must deny cross-space browser profiles");
        let allow_tail = &sb[deny_idx..];
        assert!(
            allow_tail.contains("(allow file-read* file-write*")
                && allow_tail.contains(&canon_own.to_string_lossy().to_string()),
            "must re-allow own browser profile after cross-space deny:\n{sb}"
        );
        let canon_other = resolve_canonical_for_sandbox(&other_bp);
        assert!(
            !allow_tail.contains(&canon_other.to_string_lossy().to_string()),
            "must NOT re-allow another space's browser profile"
        );
        // Non-browser-profile workspace must NOT gain Chrome ProcessSingleton write regex.
        let reg_ws = base.join("regular-ws");
        fs::create_dir_all(&reg_ws).unwrap();
        let reg_sb = render_seatbelt_profile(&SandboxSpec {
            workspace: reg_ws,
            ..spec.clone()
        })
        .unwrap();
        assert!(
            !reg_sb.contains(".org\\.chromium\\.Chromium\\."),
            "regular workspace must not receive Chrome ProcessSingleton allowance"
        );
        let bwrap = build_bwrap_args(&spec).unwrap();
        let _ = fs::remove_dir_all(&base);
        let shadowed_own = bwrap
            .windows(2)
            .any(|w| w[0] == "--tmpfs" && w[1].ends_with("/alpha/browser-profile"));
        let shadowed_other = bwrap
            .windows(2)
            .any(|w| w[0] == "--tmpfs" && w[1].ends_with("/beta/browser-profile"));
        assert!(
            !shadowed_own,
            "own browser-profile must not be shadowed by --tmpfs"
        );
        assert!(
            shadowed_other,
            "other space browser-profile must be shadowed by --tmpfs"
        );
    }

    #[test]
    fn planted_git_files_rejected_and_real_worktree_grants_packed_refs_h1_l2_l10() {
        let base = std::env::temp_dir().join(format!(
            "jeo-sb-h1-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let user_home = base.join("home");
        let launch_agents = user_home.join("Library/LaunchAgents");
        let jeo_home = user_home.join(".jeo-bot");
        let ws = base.join("ws");
        fs::create_dir_all(&launch_agents).unwrap();
        fs::create_dir_all(&jeo_home).unwrap();
        fs::create_dir_all(&ws).unwrap();

        // L-10: Workspace == $HOME or ancestor of $HOME MUST fail!
        assert!(validate_workspace_paths(&user_home, &jeo_home, Some(&user_home)).is_err());
        assert!(validate_workspace_paths(&base, &jeo_home, Some(&user_home)).is_err());

        // H-1 Attack 1: gitdir: $HOME/Library/LaunchAgents
        fs::write(
            ws.join(".git"),
            format!("gitdir: {}\n", launch_agents.display()),
        )
        .unwrap();
        assert!(
            detect_git_linked_worktree_grants(&ws, &jeo_home, Some(&user_home))
                .dirs
                .is_empty()
        );

        // H-1 Attack 2: gitdir: $HOME
        fs::write(
            ws.join(".git"),
            format!("gitdir: {}\n", user_home.display()),
        )
        .unwrap();
        assert!(
            detect_git_linked_worktree_grants(&ws, &jeo_home, Some(&user_home))
                .dirs
                .is_empty()
        );

        // H-1 Attack 3: Fake `<common>/worktrees/wt` missing back-pointer `<gitdir>/gitdir`
        let fake_common = base.join("fake-repo/.git");
        let fake_wt = fake_common.join("worktrees/wt");
        fs::create_dir_all(fake_common.join("objects")).unwrap();
        fs::create_dir_all(&fake_wt).unwrap();
        fs::write(fake_common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(fake_wt.join("commondir"), "../..\n").unwrap();
        fs::write(ws.join(".git"), format!("gitdir: {}\n", fake_wt.display())).unwrap();
        assert!(
            detect_git_linked_worktree_grants(&ws, &jeo_home, Some(&user_home))
                .dirs
                .is_empty(),
            "missing back-pointer gitdir must be rejected"
        );

        // Valid linked worktree with bidirectional pointers succeeds + includes packed-refs (L-2)
        fs::write(
            fake_wt.join("gitdir"),
            format!("{}\n", ws.join(".git").display()),
        )
        .unwrap();
        let grants = detect_git_linked_worktree_grants(&ws, &jeo_home, Some(&user_home));
        assert!(grants.dirs.len() >= 2, "expected valid dirs: {grants:?}");
        assert!(
            grants
                .literal_files
                .iter()
                .any(|p| p.ends_with("packed-refs")),
            "expected packed-refs literal grant: {grants:?}"
        );

        // Symlink .git MUST be rejected even when pointing to valid target
        #[cfg(unix)]
        {
            let ws2 = base.join("ws-sym");
            fs::create_dir_all(&ws2).unwrap();
            std::os::unix::fs::symlink(ws.join(".git"), ws2.join(".git")).unwrap();
            assert!(
                detect_git_linked_worktree_grants(&ws2, &jeo_home, Some(&user_home))
                    .dirs
                    .is_empty()
            );
        }

        // M-5: parse_env_sandbox_egress_opt distinguishes unset vs invalid
        assert!(parse_env_sandbox_egress_opt().is_ok());

        // Pass 6 L-1: `<ws>/link/..` MUST be refused BEFORE collapsing `..`, while non-symlink
        // `<ws>/sub/..` still resolves cleanly to canonical `<ws>`.
        #[cfg(unix)]
        {
            let sub = ws.join("sub");
            fs::create_dir_all(&sub).unwrap();
            let valid_parent = validate_non_symlink_workspace_dir(&sub.join("..")).unwrap();
            assert_eq!(valid_parent, fs::canonicalize(&ws).unwrap());

            let evil_link = ws.join("link");
            std::os::unix::fs::symlink(&launch_agents, &evil_link).unwrap();
            assert!(
                validate_non_symlink_workspace_dir(&evil_link.join("..")).is_err(),
                "<ws>/link/.. must be rejected before collapsing '..'"
            );
        }

        // Pass 6 L-4: Legacy relative / `~` workspace gives actionable repair hint (never `!= ''`).
        for bad in ["", ".", "~/proj", "rel/dir"] {
            let err = verify_stored_canonical_workspace_with_hint(
                bad,
                "bot 'old' workspace",
                Some("jeo-bot edit old --workspace /abs/dir"),
            )
            .unwrap_err()
            .to_string();
            assert!(
                !err.contains("!= ''") && err.contains("jeo-bot edit old --workspace"),
                "unexpected error for {bad:?}: {err}"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn seatbelt_denies_symlinked_user_and_jeo_secrets_at_real_targets_m1() {
        let base = std::env::temp_dir().join(format!(
            "jeo-sb-m1-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let user_home = base.join("home");
        let dotfiles = user_home.join("dotfiles");
        let jeo_home = base.join("jeo");
        let ws = base.join("ws");
        let tmp = base.join("tmp");
        fs::create_dir_all(dotfiles.join("aws")).unwrap();
        fs::create_dir_all(user_home.join(".ssh")).unwrap();
        fs::create_dir_all(user_home.join(".config/gh")).unwrap();
        fs::create_dir_all(user_home.join(".docker")).unwrap();
        fs::create_dir_all(&jeo_home).unwrap();
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&tmp).unwrap();

        let real_aws_creds = dotfiles.join("aws/credentials");
        let real_ssh = dotfiles.join("id_rsa");
        let real_gh = dotfiles.join("gh-hosts.yml");
        let real_docker = dotfiles.join("docker-config.json");
        let real_npmrc = dotfiles.join("npmrc");
        let real_netrc = dotfiles.join("netrc");
        let real_jeo_creds = dotfiles.join("jeo-creds.json");
        let real_jeo_vault = dotfiles.join("jeo-vault.key");
        for f in [
            &real_aws_creds,
            &real_ssh,
            &real_gh,
            &real_docker,
            &real_npmrc,
            &real_netrc,
            &real_jeo_creds,
            &real_jeo_vault,
        ] {
            fs::write(f, "SECRET\n").unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dotfiles.join("aws"), user_home.join(".aws")).unwrap();
            std::os::unix::fs::symlink(&real_ssh, user_home.join(".ssh/id_rsa")).unwrap();
            std::os::unix::fs::symlink(&real_gh, user_home.join(".config/gh/hosts.yml")).unwrap();
            std::os::unix::fs::symlink(&real_docker, user_home.join(".docker/config.json"))
                .unwrap();
            std::os::unix::fs::symlink(&real_npmrc, user_home.join(".npmrc")).unwrap();
            std::os::unix::fs::symlink(&real_netrc, user_home.join(".netrc")).unwrap();
            std::os::unix::fs::symlink(&real_jeo_creds, jeo_home.join("credentials.json")).unwrap();
            std::os::unix::fs::symlink(&real_jeo_vault, jeo_home.join("vault.key")).unwrap();
        }
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: ws,
            temp_dir: tmp,
            jeo_bot_home: jeo_home.clone(),
            user_home: Some(user_home.clone()),
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        #[cfg(unix)]
        {
            let canon_dotfiles = fs::canonicalize(&dotfiles).unwrap();
            for expected in [
                canon_dotfiles.join("aws"),
                canon_dotfiles.join("id_rsa"),
                canon_dotfiles.join("gh-hosts.yml"),
                canon_dotfiles.join("docker-config.json"),
                canon_dotfiles.join("npmrc"),
                canon_dotfiles.join("netrc"),
                canon_dotfiles.join("jeo-creds.json"),
                canon_dotfiles.join("jeo-vault.key"),
            ] {
                assert!(
                    sb.contains(&expected.to_string_lossy().to_string()),
                    "missing deny rule for canonical target {}:\n{sb}",
                    expected.display()
                );
            }
            let canon_home = fs::canonicalize(&user_home).unwrap();
            let canon_jeo = fs::canonicalize(&jeo_home).unwrap();
            for usual in [
                canon_home.join(".aws"),
                canon_home.join(".ssh"),
                canon_home.join(".config/gh"),
                canon_home.join(".docker/config.json"),
                canon_home.join(".npmrc"),
                canon_home.join(".netrc"),
                canon_jeo.join("credentials.json"),
                canon_jeo.join("vault.key"),
            ] {
                assert!(
                    sb.contains(&usual.to_string_lossy().to_string()),
                    "missing deny rule for usual path {}:\n{sb}",
                    usual.display()
                );
            }
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apfs_case_only_and_nfd_nfc_korean_workspace_paths_succeed_l2() {
        let base = std::env::temp_dir().join(format!(
            "jeo-sb-l2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let proj_upper = base.join("Proj");
        let nfd_dir = base.join("\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}");
        fs::create_dir_all(&proj_upper).unwrap();
        fs::create_dir_all(&nfd_dir).unwrap();

        let got_case = validate_non_symlink_workspace_dir(&base.join("proj")).unwrap();
        assert_eq!(got_case, fs::canonicalize(&proj_upper).unwrap());

        let got_nfc = validate_non_symlink_workspace_dir(&base.join("한글")).unwrap();
        assert_eq!(got_nfc, fs::canonicalize(&nfd_dir).unwrap());

        let stored_case = verify_stored_canonical_workspace_with_hint(
            &got_case.to_string_lossy(),
            "case-ws",
            None,
        )
        .unwrap();
        assert_eq!(stored_case, got_case);

        let sym = base.join("proj_link");
        std::os::unix::fs::symlink(&proj_upper, &sym).unwrap();
        assert!(validate_non_symlink_workspace_dir(&sym).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn r7_l1_secret_scan_filters_first_follows_nested_symlinks_handles_cycles_and_fails_closed() {
        let base = std::env::temp_dir().join(format!(
            "jeo-sb-r7l1-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let user_home = base.join("home");
        let ssh = user_home.join(".ssh");
        let aws = user_home.join(".aws");
        let dotfiles = user_home.join("dotfiles");
        let vault_ext = base.join("vault_ext/sub");
        let jeo_home = base.join("jeo");
        let ws = base.join("ws");
        let tmp = base.join("tmp");
        fs::create_dir_all(&ssh).unwrap();
        fs::create_dir_all(dotfiles.join("aws/ws")).unwrap();
        fs::create_dir_all(dotfiles.join("keys")).unwrap();
        fs::create_dir_all(&vault_ext).unwrap();
        fs::create_dir_all(&jeo_home).unwrap();
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&tmp).unwrap();

        let real_bak = dotfiles.join("real-state.db.bak");
        let nested_key = vault_ext.join("id_nested");
        fs::write(&real_bak, "SECRET\n").unwrap();
        fs::write(&nested_key, "SECRET\n").unwrap();
        fs::write(dotfiles.join("aws/credentials"), "SECRET\n").unwrap();

        // 1. ~1,500 ordinary files + linked state.db.bak in JEO_BOT_HOME MUST still deny real target
        for i in 0..1500 {
            fs::write(jeo_home.join(format!("note-{i:04}.txt")), "ok").unwrap();
        }
        std::os::unix::fs::symlink(&real_bak, jeo_home.join("state.db.bak")).unwrap();

        // 2. Nested linked folder inside ~/.ssh/keys + symlink cycle back to ~/.ssh
        std::os::unix::fs::symlink(dotfiles.join("keys"), ssh.join("keys")).unwrap();
        std::os::unix::fs::symlink(&vault_ext, dotfiles.join("keys/sub")).unwrap();
        std::os::unix::fs::symlink(&ssh, dotfiles.join("keys/self_loop")).unwrap();

        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: ws.clone(),
            temp_dir: tmp.clone(),
            jeo_bot_home: jeo_home.clone(),
            user_home: Some(user_home.clone()),
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: None,
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let bwrap = build_bwrap_args(&spec).unwrap();
        let canon_bak = fs::canonicalize(&real_bak).unwrap();
        let canon_vault = fs::canonicalize(&vault_ext).unwrap();
        assert!(
            sb.contains(&canon_bak.to_string_lossy().to_string()),
            "Seatbelt missed linked state.db.bak after 1500 ordinary files"
        );
        assert!(
            bwrap
                .iter()
                .any(|a| a == &canon_bak.to_string_lossy().to_string()),
            "bwrap missed linked state.db.bak after 1500 ordinary files"
        );
        assert!(
            sb.contains(&canon_vault.to_string_lossy().to_string()),
            "Seatbelt missed nested symlink target inside ~/.ssh/keys"
        );
        assert!(
            bwrap
                .iter()
                .any(|a| a == &canon_vault.to_string_lossy().to_string()),
            "bwrap missed nested symlink target inside ~/.ssh/keys"
        );

        // 3. Workspace inside resolved ~/.aws target MUST fail closed with InvalidPath
        std::os::unix::fs::symlink(dotfiles.join("aws"), &aws).unwrap();
        let ws_inside_aws = SandboxSpec {
            workspace: dotfiles.join("aws/ws"),
            ..spec.clone()
        };
        assert!(matches!(
            render_seatbelt_profile(&ws_inside_aws),
            Err(SandboxError::InvalidPath { .. })
        ));
        assert!(matches!(
            build_bwrap_args(&ws_inside_aws),
            Err(SandboxError::InvalidPath { .. })
        ));
        let _ = fs::remove_file(&aws);

        // 4. L-6: 300 ordinary files in ~/.ssh MUST succeed (only symlinks count toward the 256 symlink cap)
        for i in 0..300 {
            fs::write(ssh.join(format!("k-{i:03}")), "x").unwrap();
        }
        assert!(render_seatbelt_profile(&spec).is_ok());
        assert!(build_bwrap_args(&spec).is_ok());

        // 5. >256 symlinks in ~/.ssh MUST fail closed with InvalidConfig
        let sym_target = dotfiles.join("dummy_key");
        fs::write(&sym_target, "x").unwrap();
        for i in 0..260 {
            std::os::unix::fs::symlink(&sym_target, ssh.join(format!("s-{i:03}"))).unwrap();
        }
        assert!(matches!(
            render_seatbelt_profile(&spec),
            Err(SandboxError::InvalidConfig(_))
        ));
        assert!(matches!(
            build_bwrap_args(&spec),
            Err(SandboxError::InvalidConfig(_))
        ));

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn wave5a_h2_h3_seatbelt_denies_jeo_home_and_bwrap_binds_uds_after_tmpfs() {
        let base = std::env::temp_dir().join(format!(
            "jeo-sb-w5a-h23-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let jeo_home = base.join("jeo");
        let ws = base.join("ws");
        let tmp = base.join("tmp");
        let uds = jeo_home.join("run/jeo-host.sock");
        fs::create_dir_all(jeo_home.join("backups")).unwrap();
        fs::create_dir_all(jeo_home.join("telemetry")).unwrap();
        fs::create_dir_all(jeo_home.join("spaces/other/files")).unwrap();
        fs::create_dir_all(jeo_home.join("run")).unwrap();
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&tmp).unwrap();
        fs::write(jeo_home.join("router.json"), "{}").unwrap();
        fs::write(jeo_home.join("activity.key"), "secret").unwrap();
        fs::write(jeo_home.join("spaces/other/files/s.txt"), "secret").unwrap();

        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: ws.clone(),
            temp_dir: tmp.clone(),
            jeo_bot_home: jeo_home.clone(),
            user_home: None,
            extra_write_allow: vec![],
            extra_write_literal_files: vec![],
            validated_git_paths: ValidatedGitWorktreePaths::default(),
            uds_socket_allow: Some(uds.clone()),
        };

        // Seatbelt default-denies JEO_BOT_HOME and re-allows ONLY literal UDS socket path
        let sb = render_seatbelt_profile(&spec).unwrap();
        let canon_home = fs::canonicalize(&jeo_home).unwrap();
        let canon_uds = resolve_canonical_for_sandbox(&uds);
        assert!(
            sb.contains(&format!("(subpath \"{}\")", canon_home.display())),
            "Seatbelt missing jeo_home subpath deny: {sb}"
        );
        assert!(sb.contains("/backups(/.*)?$"), "missing backups deny: {sb}");
        assert!(
            sb.contains("/telemetry(/.*)?$"),
            "missing telemetry deny: {sb}"
        );
        assert!(
            sb.contains("/spaces/[^/]+/files(/.*)?$"),
            "missing spaces/*/files deny: {sb}"
        );
        assert!(
            sb.contains(&format!(
                "(allow file-read-metadata file-write-data\n  (literal \"{}\")",
                canon_uds.display()
            )) || sb.contains(&format!("(literal \"{}\")", canon_uds.display())),
            "missing UDS literal re-allow: {sb}"
        );

        // bwrap masks JEO_BOT_HOME with --tmpfs and binds UDS socket AFTER it
        let args = build_bwrap_args(&spec).unwrap();
        let tmpfs_idx = args
            .windows(2)
            .position(|w| w[0] == "--tmpfs" && w[1] == canon_home.to_string_lossy())
            .expect("bwrap missing --tmpfs jeo_home");
        let bind_idx = args
            .windows(3)
            .position(|w| {
                w[0] == "--bind"
                    && w[1] == canon_uds.to_string_lossy()
                    && w[2] == canon_uds.to_string_lossy()
            })
            .expect("bwrap missing --bind uds_socket_allow");
        assert!(
            bind_idx > tmpfs_idx,
            "UDS bind must come AFTER --tmpfs jeo_home"
        );

        // When workspace lives inside JEO_BOT_HOME, bwrap must mask backups, telemetry, router.json, activity.key, and spaces/*/files
        let inner_ws = jeo_home.join("workspaces/w1");
        fs::create_dir_all(&inner_ws).unwrap();
        let inner_spec = SandboxSpec {
            workspace: inner_ws,
            ..spec
        };
        let inner_args = build_bwrap_args(&inner_spec).unwrap();
        assert!(inner_args.iter().any(|a| a.ends_with("/backups")));
        assert!(inner_args.iter().any(|a| a.ends_with("/telemetry")));
        assert!(inner_args.iter().any(|a| a.ends_with("/router.json")));
        assert!(inner_args.iter().any(|a| a.ends_with("/activity.key")));
        assert!(inner_args
            .iter()
            .any(|a| a.ends_with("/spaces/other/files")));

        // R2-M2: bwrap always sets --unshare-pid and --die-with-parent.
        assert!(inner_args.iter().any(|a| a == "--unshare-pid"));
        assert!(inner_args.iter().any(|a| a == "--die-with-parent"));

        // R2-L3: workspaces inside JEO_BOT_HOME/spaces (except own browser-profile), backups,
        // telemetry, and arbitrary subdirs are rejected; worktrees/workspaces subdirs are allowed.
        for bad in [
            jeo_home.join("spaces"),
            jeo_home.join("spaces/other"),
            jeo_home.join("spaces/other/files"),
            jeo_home.join("backups"),
            jeo_home.join("telemetry"),
            jeo_home.join("random"),
        ] {
            fs::create_dir_all(&bad).unwrap();
            assert!(
                validate_and_resolve_workspace_paths(&bad, &jeo_home, None).is_err(),
                "R2-L3 expected rejection for workspace '{}'",
                bad.display()
            );
        }
        let own_bp = jeo_home.join("spaces/other/browser-profile");
        let wt_ok = jeo_home.join("worktrees/wt1");
        fs::create_dir_all(&own_bp).unwrap();
        fs::create_dir_all(&wt_ok).unwrap();
        assert!(validate_and_resolve_workspace_paths(&own_bp, &jeo_home, None).is_ok());
        assert!(validate_and_resolve_workspace_paths(&wt_ok, &jeo_home, None).is_ok());

        let _ = fs::remove_dir_all(&base);
    }
}
