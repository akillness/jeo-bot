//! Cross-OS sandbox backend (`macOS Seatbelt` · `Linux bwrap` · `WindowsGuard`).
//!
//! Zero `unsafe`. Enforces:
//! - macOS Seatbelt (`sandbox-exec -p <inline-profile>`, zero `.sb` files on disk) denying both
//!   usual and canonical/symlinked secret paths + `$JEO_BOT_HOME/state.db` and writes outside
//!   workspace + isolated temp dir.
//! - Linux Bubblewrap (`bwrap`) argv generation with `--unshare-pid`, `--die-with-parent`,
//!   `--ro-bind`, workspace `--bind`, `--tmpfs`, secret masking, observe fallback, enforce fail-closed.
//! - Windows `WindowsGuard`: canonicalized workspace containment (blocking UNC, drive roots,
//!   symlinks, secret dirs, `state.db`), scrubbed allowlist env, `taskkill /T /F /PID` cleanup.

use jeo_bot_policy::{
    clamp_sandbox_timeout_secs, decide_sandbox_execution, has_ld_prefix, is_sandbox_enforced,
    redact_secrets, SandboxBackendState, SandboxExecDecision, SandboxPolicyMode,
    SANDBOX_MAX_OUTPUT_BYTES, SANDBOX_SECRET_SCAN_MAX_DEPTH,
};
use jeo_bot_store::{random_hex, NewSandboxAudit, StateDb};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

const SECRET_DIR_SCAN_MAX_ENTRIES: usize = 2048;
const SECRET_DIR_SCAN_MAX_SYMLINKS: usize = 256;
const JEO_HOME_SECRET_CAP: usize = 256;

const USER_SECRET_DIRS: &[&str] = &[
    ".aws",
    ".ssh",
    ".gnupg",
    ".config/gh",
    ".kube",
    ".docker",
    ".config/gcloud",
    ".azure",
    "Library/Keychains",
];

const USER_SECRET_FILES: &[&str] = &[".npmrc", ".netrc", ".git-credentials", ".pypirc"];

const JEO_HOME_SECRET_FILES: &[&str] = &[
    "state.db",
    "state.db-wal",
    "state.db-shm",
    "kg.db",
    "kg.db-wal",
    "kg.db-shm",
    "proxy.key",
];

const SAFE_ENV_KEYS: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "HOME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "NO_COLOR",
    "TZ",
];

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("sandbox invalid path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },
    #[error("sandbox backend unavailable on {os}: {reason}")]
    DriverUnavailable { os: String, reason: String },
    #[error("sandbox policy blocked execution: {0}")]
    PolicyBlocked(String),
    #[error("sandbox invalid config: {0}")]
    InvalidConfig(String),
    #[error("sandbox io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackendKind {
    Seatbelt,
    Bubblewrap,
    WindowsGuard,
    None,
}

impl SandboxBackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seatbelt => "seatbelt",
            Self::Bubblewrap => "bwrap",
            Self::WindowsGuard => "windows_guard",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxEgressMode {
    Deny,
    LoopbackOnly,
    Allow,
}

impl SandboxEgressMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::LoopbackOnly => "loopback_only",
            Self::Allow => "allow",
        }
    }
}

impl fmt::Display for SandboxEgressMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SandboxEgressMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "deny" => Ok(Self::Deny),
            "loopback_only" | "loopback" => Ok(Self::LoopbackOnly),
            "allow" => Ok(Self::Allow),
            other => Err(format!(
                "invalid egress mode '{other}' (expected deny|loopback_only|allow)"
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxStatus {
    pub os: String,
    pub backend: SandboxBackendKind,
    pub backend_available: bool,
    pub backend_binary: Option<String>,
    pub mode: SandboxPolicyMode,
    pub kernel_isolated: bool,
    pub guardrails: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct SandboxRunRequest {
    pub mode: SandboxPolicyMode,
    pub egress: SandboxEgressMode,
    pub workspace: PathBuf,
    pub jeo_bot_home: PathBuf,
    pub user_home: Option<PathBuf>,
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxRunResult {
    pub backend: SandboxBackendKind,
    pub mode: SandboxPolicyMode,
    pub egress: SandboxEgressMode,
    pub decision: String,
    pub enforced: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxCheckProbe {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxSelfCheckReport {
    pub ok: bool,
    pub status: SandboxStatus,
    pub probes: Vec<SandboxCheckProbe>,
}

#[derive(Debug, Default)]
pub struct SecretDenySet {
    pub dirs: BTreeSet<PathBuf>,
    pub files: BTreeSet<PathBuf>,
}

struct TempDirGuard(Option<PathBuf>);

impl TempDirGuard {
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new("."))
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_dir_all(p);
        }
    }
}

pub fn detect_sandbox_status(mode: SandboxPolicyMode) -> SandboxStatus {
    let os = std::env::consts::OS.to_string();
    #[cfg(target_os = "macos")]
    {
        let bin = Path::new("/usr/bin/sandbox-exec");
        let avail = bin.is_file();
        SandboxStatus {
            os,
            backend: if avail {
                SandboxBackendKind::Seatbelt
            } else {
                SandboxBackendKind::None
            },
            backend_available: avail,
            backend_binary: avail.then(|| bin.display().to_string()),
            mode,
            kernel_isolated: avail,
            guardrails: vec![
                "inline_sbpl_no_disk_profile".into(),
                "deny_write_outside_workspace_tmp".into(),
                "deny_secret_and_symlink_targets".into(),
                "deny_state_db".into(),
                "toctou_inode_recheck".into(),
            ],
            note: if avail {
                "macOS Seatbelt (sandbox-exec -p) ready".into()
            } else {
                "sandbox-exec not found; enforce mode fails closed".into()
            },
        }
    }
    #[cfg(target_os = "linux")]
    {
        let bwrap = find_linux_bwrap();
        let avail = bwrap.is_some();
        SandboxStatus {
            os,
            backend: if avail {
                SandboxBackendKind::Bubblewrap
            } else {
                SandboxBackendKind::None
            },
            backend_available: avail,
            backend_binary: bwrap.map(|p| p.display().to_string()),
            mode,
            kernel_isolated: avail,
            guardrails: vec![
                "unshare_pid_die_with_parent".into(),
                "ro_bind_root_bind_workspace".into(),
                "tmpfs_and_null_secret_masking".into(),
                "observe_fallback_enforce_fail_closed".into(),
            ],
            note: if avail {
                "Linux Bubblewrap (bwrap) ready".into()
            } else {
                "bwrap not installed; observe warns and falls back, enforce fails closed".into()
            },
        }
    }
    #[cfg(windows)]
    {
        SandboxStatus {
            os,
            backend: SandboxBackendKind::WindowsGuard,
            backend_available: true,
            backend_binary: None,
            mode,
            kernel_isolated: false,
            guardrails: vec![
                "canonical_workspace_containment".into(),
                "block_unc_drive_root_symlink".into(),
                "scrubbed_allowlist_env".into(),
                "taskkill_tree_cleanup".into(),
            ],
            note: "WindowsGuard active (user-space containment + scrubbed env + taskkill tree cleanup; no kernel FS sandbox)".into(),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        SandboxStatus {
            os,
            backend: SandboxBackendKind::None,
            backend_available: false,
            backend_binary: None,
            mode,
            kernel_isolated: false,
            guardrails: vec!["scrubbed_allowlist_env".into()],
            note: "No OS sandbox backend on this platform".into(),
        }
    }
}

#[cfg(target_os = "linux")]
fn find_linux_bwrap() -> Option<PathBuf> {
    let fixed = PathBuf::from("/usr/bin/bwrap");
    if fixed.is_file() {
        return Some(fixed);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join("bwrap");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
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

fn strip_verbatim_disk_prefix(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix(r"\\?\")?;
    let bytes = rest.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return Some(&rest[2..]);
    }
    None
}

fn is_unc_or_root_path(raw: &str, path: &Path) -> bool {
    if let Some(rest) = strip_verbatim_disk_prefix(raw) {
        return rest.trim_start_matches(['\\', '/']).is_empty();
    }
    if raw.starts_with("\\\\") || raw.starts_with("//") {
        return true;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &raw[2..];
        if rest.trim_start_matches(['\\', '/']).is_empty() {
            return true;
        }
    }
    let mut normal_count = 0usize;
    let mut has_root = false;
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => match p.kind() {
                Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) | Prefix::DeviceNS(_) => {
                    return true;
                }
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::Verbatim(_) => {}
            },
            Component::RootDir => has_root = true,
            Component::Normal(_) => normal_count += 1,
            Component::CurDir | Component::ParentDir => {}
        }
    }
    has_root && normal_count == 0
}

fn is_bwrap_env_unavailable_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    if !lower.contains("bwrap:") {
        return false;
    }
    [
        "namespace",
        "uid map",
        "permission denied",
        "operation not permitted",
        "setns",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(unix)]
fn collect_prefix_inodes(path: &Path, raw: &str) -> Result<Vec<(u64, u64)>, SandboxError> {
    use std::os::unix::fs::MetadataExt;
    let mut cur = PathBuf::new();
    let mut out = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: "unexpected '..' inside canonical path".to_string(),
                });
            }
            Component::Normal(s) => {
                cur.push(s);
                let meta = fs::symlink_metadata(&cur).map_err(|e| SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: format!("cannot stat '{}': {e}", cur.display()),
                })?;
                if meta.file_type().is_symlink() && !is_macos_system_root_symlink(&cur) {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!("path component '{}' is a symlink", cur.display()),
                    });
                }
                let eff = if is_macos_system_root_symlink(&cur) {
                    fs::metadata(&cur).unwrap_or(meta)
                } else {
                    meta
                };
                out.push((eff.dev(), eff.ino()));
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct ValidatedWorkspace {
    pub canonical: PathBuf,
    #[cfg(unix)]
    prefix_inodes: Vec<(u64, u64)>,
}

/// Validates workspace path BEFORE collapsing `..`, blocks UNC/drive-root/symlinks,
/// and captures canonical `(dev, ino)` chain on Unix for TOCTOU verification and
/// APFS case-insensitive / NFC-NFD compatibility.
pub fn validate_workspace_for_sandbox(
    workspace: &Path,
    jeo_bot_home: &Path,
    user_home: Option<&Path>,
) -> Result<ValidatedWorkspace, SandboxError> {
    let raw = workspace.to_string_lossy();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace path is empty or contains control characters".to_string(),
        });
    }
    if is_unc_or_root_path(&raw, workspace) {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace cannot be a UNC path or filesystem/drive root".to_string(),
        });
    }
    let joined = if workspace.is_absolute() {
        workspace.to_path_buf()
    } else {
        std::env::current_dir()?.join(workspace)
    };
    if is_unc_or_root_path(&joined.to_string_lossy(), &joined) {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace cannot resolve to a UNC path or root".to_string(),
        });
    }

    // Walk raw components BEFORE collapsing `..` to catch `<ws>/link/..`.
    let mut cur = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::Normal(s) => {
                cur.push(s);
                let meta = fs::symlink_metadata(&cur).map_err(|e| SandboxError::InvalidPath {
                    path: raw.to_string(),
                    reason: format!("workspace component '{}' unreadable: {e}", cur.display()),
                })?;
                if meta.file_type().is_symlink() && !is_macos_system_root_symlink(&cur) {
                    return Err(SandboxError::InvalidPath {
                        path: raw.to_string(),
                        reason: format!(
                            "workspace component '{}' must not be a symlink",
                            cur.display()
                        ),
                    });
                }
            }
            Component::ParentDir => {
                if cur.parent().is_some() {
                    cur.pop();
                }
            }
        }
    }
    let meta = fs::symlink_metadata(&cur).map_err(|e| SandboxError::InvalidPath {
        path: raw.to_string(),
        reason: format!("workspace stat failed: {e}"),
    })?;
    if !meta.file_type().is_dir() {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace must be an existing directory".to_string(),
        });
    }
    let canonical = fs::canonicalize(&cur).map_err(|e| SandboxError::InvalidPath {
        path: raw.to_string(),
        reason: format!("canonicalize failed: {e}"),
    })?;
    if is_unc_or_root_path(&canonical.to_string_lossy(), &canonical) {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "canonical workspace resolves to UNC or filesystem root".to_string(),
        });
    }

    let c_home = resolve_canonical_lenient(jeo_bot_home);
    if c_home.starts_with(&canonical) {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace must not equal or contain JEO_BOT_HOME".to_string(),
        });
    }
    if canonical.starts_with(&c_home) {
        let allowed_wt = c_home.join("worktrees");
        let allowed_ws = c_home.join("workspaces");
        let ok_wt = canonical.starts_with(&allowed_wt) && canonical != allowed_wt;
        let ok_ws = canonical.starts_with(&allowed_ws) && canonical != allowed_ws;
        if !ok_wt && !ok_ws {
            return Err(SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: "workspace must not reside directly inside protected JEO_BOT_HOME"
                    .to_string(),
            });
        }
    }
    if let Some(uh) = user_home.filter(|p| !p.as_os_str().is_empty()) {
        let c_uh = resolve_canonical_lenient(uh);
        if c_uh.starts_with(&canonical) {
            return Err(SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: "workspace must not equal or contain HOME".to_string(),
            });
        }
    }

    #[cfg(unix)]
    let prefix_inodes = collect_prefix_inodes(&canonical, &raw)?;
    Ok(ValidatedWorkspace {
        canonical,
        #[cfg(unix)]
        prefix_inodes,
    })
}

fn recheck_workspace_no_toctou(ws: &ValidatedWorkspace) -> Result<(), SandboxError> {
    let raw = ws.canonical.to_string_lossy();
    let meta = fs::symlink_metadata(&ws.canonical).map_err(|e| SandboxError::InvalidPath {
        path: raw.to_string(),
        reason: format!("workspace TOCTOU check failed: {e}"),
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(SandboxError::InvalidPath {
            path: raw.to_string(),
            reason: "workspace replaced with symlink or non-directory before exec".to_string(),
        });
    }
    #[cfg(unix)]
    {
        let now_inodes = collect_prefix_inodes(&ws.canonical, &raw)?;
        if now_inodes != ws.prefix_inodes {
            return Err(SandboxError::InvalidPath {
                path: raw.to_string(),
                reason: "workspace inode chain changed before exec (possible TOCTOU swap)"
                    .to_string(),
            });
        }
    }
    Ok(())
}

fn resolve_canonical_lenient(path: &Path) -> PathBuf {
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

fn push_os_aliases(set: &mut BTreeSet<PathBuf>, path: &Path) {
    set.insert(path.to_path_buf());
    #[cfg(target_os = "macos")]
    {
        for (real, legacy) in [
            ("/private/var", "/var"),
            ("/private/tmp", "/tmp"),
            ("/private/etc", "/etc"),
        ] {
            if let Ok(rest) = path.strip_prefix(real) {
                set.insert(Path::new(legacy).join(rest));
                return;
            }
            if let Ok(rest) = path.strip_prefix(legacy) {
                set.insert(Path::new(real).join(rest));
                return;
            }
        }
    }
}

fn is_safe_secret_dir(dir: &Path, user_home: Option<&Path>, ws: &Path, tmp: &Path) -> bool {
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
    if ws.starts_with(dir) || tmp.starts_with(dir) {
        return false;
    }
    true
}

fn walk_secret_symlinks(
    dir: &Path,
    depth: usize,
    entry_budget: &mut usize,
    symlink_budget: &mut usize,
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        if *entry_budget == 0 {
            return;
        }
        *entry_budget -= 1;
        let path = ent.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if *symlink_budget == 0 {
                return;
            }
            *symlink_budget -= 1;
            if let Ok(target) = fs::canonicalize(&path) {
                out.push(target);
            }
        } else if meta.file_type().is_dir() && depth < SANDBOX_SECRET_SCAN_MAX_DEPTH as usize {
            walk_secret_symlinks(&path, depth + 1, entry_budget, symlink_budget, out);
        }
    }
}

pub fn collect_secret_deny_paths(
    jeo_bot_home: &Path,
    user_home: Option<&Path>,
    workspace: &Path,
    temp_dir: &Path,
) -> Result<SecretDenySet, SandboxError> {
    let mut out = SecretDenySet::default();
    let canon_ws = resolve_canonical_lenient(workspace);
    let canon_tmp = resolve_canonical_lenient(temp_dir);
    let canon_uh = user_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(resolve_canonical_lenient);

    if let Some(ref uh) = canon_uh {
        for rel in USER_SECRET_DIRS {
            let usual = uh.join(rel);
            if is_safe_secret_dir(&usual, canon_uh.as_deref(), &canon_ws, &canon_tmp) {
                push_os_aliases(&mut out.dirs, &usual);
            }
            if let Ok(canon) = fs::canonicalize(&usual) {
                if canon != usual {
                    if canon.is_dir()
                        && (canon_ws.starts_with(&canon) || canon_tmp.starts_with(&canon))
                    {
                        return Err(SandboxError::InvalidPath {
                            path: workspace.display().to_string(),
                            reason: format!(
                                "workspace or temp dir lies inside resolved secret dir '{}'",
                                canon.display()
                            ),
                        });
                    }
                    if canon.is_dir() {
                        if is_safe_secret_dir(&canon, canon_uh.as_deref(), &canon_ws, &canon_tmp) {
                            push_os_aliases(&mut out.dirs, &canon);
                        }
                    } else {
                        push_os_aliases(&mut out.files, &canon);
                    }
                }
            }
            let mut entry_budget = SECRET_DIR_SCAN_MAX_ENTRIES;
            let mut symlink_budget = SECRET_DIR_SCAN_MAX_SYMLINKS;
            let mut targets = Vec::new();
            walk_secret_symlinks(
                &usual,
                0,
                &mut entry_budget,
                &mut symlink_budget,
                &mut targets,
            );
            for t in targets {
                if t.is_dir() {
                    if canon_ws.starts_with(&t) || canon_tmp.starts_with(&t) {
                        return Err(SandboxError::InvalidPath {
                            path: workspace.display().to_string(),
                            reason: format!(
                                "workspace or temp dir lies inside symlinked secret target '{}'",
                                t.display()
                            ),
                        });
                    }
                    if is_safe_secret_dir(&t, canon_uh.as_deref(), &canon_ws, &canon_tmp) {
                        push_os_aliases(&mut out.dirs, &t);
                    }
                } else {
                    push_os_aliases(&mut out.files, &t);
                }
            }
        }
        for rel in USER_SECRET_FILES {
            let usual = uh.join(rel);
            push_os_aliases(&mut out.files, &usual);
            if let Ok(canon) = fs::canonicalize(&usual) {
                if canon != usual {
                    if canon.is_dir() {
                        if is_safe_secret_dir(&canon, canon_uh.as_deref(), &canon_ws, &canon_tmp) {
                            push_os_aliases(&mut out.dirs, &canon);
                        }
                    } else {
                        push_os_aliases(&mut out.files, &canon);
                    }
                }
            }
        }
    }

    // Always deny `$JEO_BOT_HOME` database, WAL, key, and token files (usual + canonical aliases).
    let canon_jh = resolve_canonical_lenient(jeo_bot_home);
    for fname in JEO_HOME_SECRET_FILES {
        let p = canon_jh.join(fname);
        push_os_aliases(&mut out.files, &p);
        if let Ok(c) = fs::canonicalize(&p) {
            push_os_aliases(&mut out.files, &c);
        }
    }
    if let Ok(entries) = fs::read_dir(&canon_jh) {
        let mut count = 0usize;
        for ent in entries.flatten() {
            if count >= JEO_HOME_SECRET_CAP {
                break;
            }
            let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".token")
                || name.ends_with(".key")
                || name.ends_with(".db")
                || name.ends_with(".db-wal")
                || name.ends_with(".db-shm")
            {
                let p = ent.path();
                push_os_aliases(&mut out.files, &p);
                if let Ok(c) = fs::canonicalize(&p) {
                    push_os_aliases(&mut out.files, &c);
                }
                count += 1;
            }
        }
    }

    Ok(out)
}

fn escape_sbpl_path(path: &Path) -> Result<String, SandboxError> {
    let s = path.to_string_lossy();
    if s.is_empty() || s.contains('\0') || s.contains('\r') || s.contains('\n') {
        return Err(SandboxError::InvalidPath {
            path: s.to_string(),
            reason: "path is empty or contains control characters".to_string(),
        });
    }
    Ok(s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Generates an inline macOS Seatbelt SBPL profile (passed via `sandbox-exec -p`, never written to disk).
pub fn build_seatbelt_profile(
    workspace: &Path,
    temp_dir: &Path,
    egress: SandboxEgressMode,
    secrets: &SecretDenySet,
) -> Result<String, SandboxError> {
    let mut ws_variants = BTreeSet::new();
    push_os_aliases(&mut ws_variants, workspace);
    let mut tmp_variants = BTreeSet::new();
    push_os_aliases(&mut tmp_variants, temp_dir);

    let mut sb = String::with_capacity(2048);
    sb.push_str("(version 1)\n");
    sb.push_str("(allow default)\n");
    sb.push_str("(deny file-write* (subpath \"/\"))\n");
    sb.push_str("(allow file-write*\n");
    sb.push_str("  (literal \"/dev/null\")\n");
    sb.push_str("  (literal \"/dev/zero\")\n");
    sb.push_str("  (literal \"/dev/tty\")\n");
    sb.push_str("  (literal \"/dev/dtracehelper\")\n");
    for p in &ws_variants {
        sb.push_str(&format!("  (subpath \"{}\")\n", escape_sbpl_path(p)?));
    }
    for p in &tmp_variants {
        sb.push_str(&format!("  (subpath \"{}\")\n", escape_sbpl_path(p)?));
    }
    sb.push_str(")\n");

    match egress {
        SandboxEgressMode::Deny => {
            sb.push_str("(deny network-outbound)\n");
        }
        SandboxEgressMode::LoopbackOnly => {
            sb.push_str("(deny network-outbound)\n");
            sb.push_str("(allow network-outbound (remote ip \"localhost:*\"))\n");
        }
        SandboxEgressMode::Allow => {}
    }

    // Secret denies MUST come LAST so last-match-wins overrides `(allow default)` and workspace grants.
    if !secrets.dirs.is_empty() || !secrets.files.is_empty() {
        sb.push_str("(deny file-read* file-write*\n");
        for d in &secrets.dirs {
            sb.push_str(&format!("  (subpath \"{}\")\n", escape_sbpl_path(d)?));
        }
        for f in &secrets.files {
            sb.push_str(&format!("  (literal \"{}\")\n", escape_sbpl_path(f)?));
        }
        sb.push_str(")\n");
    }
    Ok(sb)
}

/// Generates validated Linux Bubblewrap (`bwrap`) argv.
pub fn build_bwrap_argv(
    workspace: &Path,
    temp_dir: &Path,
    egress: SandboxEgressMode,
    secrets: &SecretDenySet,
    program: &str,
    args: &[String],
) -> Result<Vec<String>, SandboxError> {
    let ws = workspace.to_string_lossy().to_string();
    let tmp = temp_dir.to_string_lossy().to_string();
    if ws.is_empty() || tmp.is_empty() || program.trim().is_empty() {
        return Err(SandboxError::InvalidConfig(
            "bwrap workspace, temp_dir, and program must be non-empty".to_string(),
        ));
    }
    let mut argv = vec![
        "--unshare-pid".to_string(),
        "--die-with-parent".to_string(),
        "--new-session".to_string(),
        "--ro-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
        "--proc".to_string(),
        "/proc".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
        "--bind".to_string(),
        ws.clone(),
        ws.clone(),
        "--bind".to_string(),
        tmp.clone(),
        tmp,
        "--chdir".to_string(),
        ws,
    ];
    if egress == SandboxEgressMode::Deny {
        argv.push("--unshare-net".to_string());
    }
    // Mask existing secret directories and files (including resolved symlink targets).
    for d in &secrets.dirs {
        if d.is_dir() {
            argv.push("--tmpfs".to_string());
            argv.push(d.to_string_lossy().to_string());
        }
    }
    for f in &secrets.files {
        if f.is_file() {
            argv.push("--ro-bind".to_string());
            argv.push("/dev/null".to_string());
            argv.push(f.to_string_lossy().to_string());
        }
    }
    argv.push("--".to_string());
    argv.push(program.to_string());
    argv.extend(args.iter().cloned());
    Ok(argv)
}

/// Scrubs subprocess environment using a strict safe allowlist and strips `LD_`/`DYLD_`/secret vars.
pub fn build_scrubbed_sandbox_env(
    extra: &BTreeMap<String, String>,
    temp_dir: &Path,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in std::env::vars() {
        let upper = k.to_ascii_uppercase();
        if has_ld_prefix(&k)
            || upper.starts_with("DYLD_")
            || !SAFE_ENV_KEYS.contains(&upper.as_str())
        {
            continue;
        }
        out.insert(k, v);
    }
    for (k, v) in extra {
        let upper = k.to_ascii_uppercase();
        if has_ld_prefix(k)
            || upper.starts_with("DYLD_")
            || upper.contains("SECRET")
            || upper.contains("TOKEN")
            || upper.contains("API_KEY")
            || upper.contains("PASSWORD")
            || upper.contains("CREDENTIAL")
        {
            continue;
        }
        out.insert(k.clone(), v.clone());
    }
    let tmp_s = temp_dir.to_string_lossy().to_string();
    out.insert("TMPDIR".to_string(), tmp_s.clone());
    out.insert("TEMP".to_string(), tmp_s.clone());
    out.insert("TMP".to_string(), tmp_s);
    out
}

fn check_windows_guard_args(
    args: &[String],
    secrets: &SecretDenySet,
    enforced: bool,
) -> Result<(), SandboxError> {
    if !enforced {
        return Ok(());
    }
    for arg in args {
        let norm = arg.replace('\\', "/").to_ascii_lowercase();
        for d in &secrets.dirs {
            let ds = d.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if !ds.is_empty() && norm.contains(&ds) {
                return Err(SandboxError::PolicyBlocked(format!(
                    "WindowsGuard blocked argument referencing secret dir '{ds}'"
                )));
            }
        }
        for f in &secrets.files {
            let fs_s = f.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if !fs_s.is_empty() && norm.contains(&fs_s) {
                return Err(SandboxError::PolicyBlocked(format!(
                    "WindowsGuard blocked argument referencing secret file '{fs_s}'"
                )));
            }
        }
    }
    Ok(())
}

fn create_isolated_temp_dir(jeo_bot_home: &Path) -> Result<TempDirGuard, SandboxError> {
    let base = std::env::temp_dir();
    let canon_jh = resolve_canonical_lenient(jeo_bot_home);
    let cand_base = if resolve_canonical_lenient(&base).starts_with(&canon_jh) {
        #[cfg(unix)]
        {
            PathBuf::from("/tmp")
        }
        #[cfg(not(unix))]
        {
            base
        }
    } else {
        base
    };
    let dir = cand_base.join(format!(
        "jeo-sb-{}",
        random_hex(8).map_err(|e| SandboxError::Io(std::io::Error::other(e.to_string())))?
    ));
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    Ok(TempDirGuard(Some(dir)))
}

fn read_pipe_bounded<R: Read + Send + 'static>(
    mut reader: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.min(4096));
        let mut chunk = [0u8; 2048];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let rem = cap.saturating_sub(buf.len());
                    if rem > 0 {
                        buf.extend_from_slice(&chunk[..n.min(rem)]);
                    }
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
    });
    rx
}

fn kill_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct CapturedProcess {
    exit_code: Option<i32>,
    timed_out: bool,
    duration_ms: u64,
    stdout_raw: String,
    stderr_raw: String,
}

fn spawn_and_capture(
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: &Path,
    timeout: Duration,
    os_name: &str,
) -> Result<CapturedProcess, SandboxError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_clear()
        .envs(env)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let start = Instant::now();
    let mut child = cmd.spawn().map_err(|e| SandboxError::DriverUnavailable {
        os: os_name.to_string(),
        reason: format!("spawn '{program}' failed: {e}"),
    })?;
    let cap = SANDBOX_MAX_OUTPUT_BYTES as usize;
    let out_rx = child.stdout.take().map(|r| read_pipe_bounded(r, cap));
    let err_rx = child.stderr.take().map(|r| read_pipe_bounded(r, cap));

    let mut timed_out = false;
    let exit_status = loop {
        match child.try_wait()? {
            Some(st) => break Some(st),
            None => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    kill_process_tree(&mut child);
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    };
    let duration_ms = start.elapsed().as_millis() as u64;
    let stdout_raw = out_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok())
        .unwrap_or_default();
    let stderr_raw = err_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok())
        .unwrap_or_default();
    let exit_code = exit_status.and_then(|s| s.code());
    Ok(CapturedProcess {
        exit_code,
        timed_out,
        duration_ms,
        stdout_raw,
        stderr_raw,
    })
}

pub fn run_sandboxed(
    req: &SandboxRunRequest,
    audit_db: Option<&StateDb>,
) -> Result<SandboxRunResult, SandboxError> {
    let status = detect_sandbox_status(req.mode);
    let backend_state = if status.backend_available {
        SandboxBackendState::Available
    } else {
        SandboxBackendState::Unavailable
    };
    let decision = decide_sandbox_execution(req.mode, backend_state);
    let mut decision_str = match decision {
        SandboxExecDecision::RunUnsandboxed => "run_unsandboxed",
        SandboxExecDecision::RunSandboxed => "run_sandboxed",
        SandboxExecDecision::WarnAndFallback => "warn_and_fallback",
        SandboxExecDecision::DenyFailClosed => "deny_fail_closed",
    };

    if decision == SandboxExecDecision::DenyFailClosed {
        if let Some(db) = audit_db {
            let _ = db.append_sandbox_audit(&NewSandboxAudit {
                backend: status.backend.as_str().to_string(),
                mode: req.mode.as_str().to_string(),
                workspace_redacted: "<workspace>".to_string(),
                command_name: req.program.clone(),
                enforced: true,
                decision: decision_str.to_string(),
                exit_code: None,
                duration_ms: 0,
                detail_redacted: status.note.clone(),
            });
        }
        return Err(SandboxError::DriverUnavailable {
            os: status.os,
            reason: status.note,
        });
    }

    let validated = validate_workspace_for_sandbox(
        &req.workspace,
        &req.jeo_bot_home,
        req.user_home.as_deref(),
    )?;
    let temp_guard = create_isolated_temp_dir(&req.jeo_bot_home)?;
    let temp_dir = resolve_canonical_lenient(temp_guard.path());
    let secrets = collect_secret_deny_paths(
        &req.jeo_bot_home,
        req.user_home.as_deref(),
        &validated.canonical,
        &temp_dir,
    )?;
    let env = build_scrubbed_sandbox_env(&req.env, &temp_dir);
    let timeout = Duration::from_secs(clamp_sandbox_timeout_secs(req.timeout_secs));
    let mut warning = None;

    let (eff_program, eff_args, enforced) = match decision {
        SandboxExecDecision::RunUnsandboxed => (req.program.clone(), req.args.clone(), false),
        SandboxExecDecision::WarnAndFallback => {
            warning = Some(format!(
                "sandbox backend unavailable on {}; ran unsandboxed in observe mode",
                status.os
            ));
            (req.program.clone(), req.args.clone(), false)
        }
        SandboxExecDecision::RunSandboxed => match status.backend {
            SandboxBackendKind::Seatbelt => {
                let profile =
                    build_seatbelt_profile(&validated.canonical, &temp_dir, req.egress, &secrets)?;
                let mut a = vec!["-p".to_string(), profile, req.program.clone()];
                a.extend(req.args.iter().cloned());
                (
                    status
                        .backend_binary
                        .clone()
                        .unwrap_or_else(|| "/usr/bin/sandbox-exec".to_string()),
                    a,
                    is_sandbox_enforced(req.mode),
                )
            }
            SandboxBackendKind::Bubblewrap => {
                let a = build_bwrap_argv(
                    &validated.canonical,
                    &temp_dir,
                    req.egress,
                    &secrets,
                    &req.program,
                    &req.args,
                )?;
                (
                    status
                        .backend_binary
                        .clone()
                        .unwrap_or_else(|| "bwrap".to_string()),
                    a,
                    is_sandbox_enforced(req.mode),
                )
            }
            SandboxBackendKind::WindowsGuard => {
                check_windows_guard_args(&req.args, &secrets, is_sandbox_enforced(req.mode))?;
                (
                    req.program.clone(),
                    req.args.clone(),
                    is_sandbox_enforced(req.mode),
                )
            }
            SandboxBackendKind::None => {
                return Err(SandboxError::DriverUnavailable {
                    os: status.os,
                    reason: "no sandbox backend".to_string(),
                });
            }
        },
        SandboxExecDecision::DenyFailClosed => unreachable!(),
    };

    // Re-check workspace inode chain right before spawn to eliminate symlink swap TOCTOU.
    recheck_workspace_no_toctou(&validated)?;

    let mut cap_res = spawn_and_capture(
        &eff_program,
        &eff_args,
        &env,
        &validated.canonical,
        timeout,
        &status.os,
    )?;

    if status.backend == SandboxBackendKind::Bubblewrap
        && req.mode == SandboxPolicyMode::Observe
        && !enforced
        && !cap_res.timed_out
        && cap_res.exit_code != Some(0)
        && cap_res.stdout_raw.is_empty()
        && is_bwrap_env_unavailable_stderr(&cap_res.stderr_raw)
    {
        recheck_workspace_no_toctou(&validated)?;
        warning = Some(
            "bwrap could not create a user namespace on this Linux host; ran unsandboxed in observe mode"
                .to_string(),
        );
        decision_str = "warn_and_fallback";
        cap_res = spawn_and_capture(
            &req.program,
            &req.args,
            &env,
            &validated.canonical,
            timeout,
            &status.os,
        )?;
    }

    let CapturedProcess {
        exit_code,
        timed_out,
        duration_ms,
        stdout_raw,
        stderr_raw,
    } = cap_res;
    let stdout = redact_secrets(&stdout_raw).text;
    let stderr = redact_secrets(&stderr_raw).text;

    if let Some(db) = audit_db {
        let _ = db.append_sandbox_audit(&NewSandboxAudit {
            backend: status.backend.as_str().to_string(),
            mode: req.mode.as_str().to_string(),
            workspace_redacted: "<workspace>".to_string(),
            command_name: req.program.clone(),
            enforced,
            decision: decision_str.to_string(),
            exit_code,
            duration_ms: duration_ms as i64,
            detail_redacted: if timed_out {
                "timed_out".to_string()
            } else {
                warning.clone().unwrap_or_default()
            },
        });
    }

    Ok(SandboxRunResult {
        backend: status.backend,
        mode: req.mode,
        egress: req.egress,
        decision: decision_str.to_string(),
        enforced,
        exit_code,
        timed_out,
        duration_ms,
        stdout,
        stderr,
        warning,
    })
}

pub fn run_sandbox_self_check(
    jeo_bot_home: &Path,
    workspace: &Path,
    user_home: Option<&Path>,
    mode: SandboxPolicyMode,
    audit_db: Option<&StateDb>,
) -> SandboxSelfCheckReport {
    let status = detect_sandbox_status(mode);
    let mut probes = Vec::new();

    let ws_res = validate_workspace_for_sandbox(workspace, jeo_bot_home, user_home);
    probes.push(SandboxCheckProbe {
        name: "workspace_validation".into(),
        passed: ws_res.is_ok(),
        detail: match &ws_res {
            Ok(_) => "canonical non-symlink workspace verified".into(),
            Err(e) => e.to_string(),
        },
    });

    #[cfg(target_os = "macos")]
    if status.backend == SandboxBackendKind::Seatbelt
        && mode != SandboxPolicyMode::Off
        && ws_res.is_ok()
    {
        let outside = create_isolated_temp_dir(jeo_bot_home);
        if let Ok(out_guard) = outside {
            let probe_out = out_guard.path().join("outside-denied.txt");
            let probe_in = workspace.join(".jeo-sb-probe.tmp");
            let req_in = SandboxRunRequest {
                mode: SandboxPolicyMode::Enforce,
                egress: SandboxEgressMode::Deny,
                workspace: workspace.to_path_buf(),
                jeo_bot_home: jeo_bot_home.to_path_buf(),
                user_home: user_home.map(Path::to_path_buf),
                program: "/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    format!(
                        "echo ok > '{}' && rm -f '{}'",
                        probe_in.display(),
                        probe_in.display()
                    ),
                ],
                env: BTreeMap::new(),
                timeout_secs: 10,
            };
            let ok_in = run_sandboxed(&req_in, audit_db)
                .map(|r| r.exit_code == Some(0))
                .unwrap_or(false);
            probes.push(SandboxCheckProbe {
                name: "seatbelt_write_inside_allowed".into(),
                passed: ok_in,
                detail: if ok_in {
                    "write inside workspace succeeded".into()
                } else {
                    "write inside workspace failed".into()
                },
            });
            let req_out = SandboxRunRequest {
                args: vec![
                    "-c".into(),
                    format!("echo blocked > '{}'", probe_out.display()),
                ],
                ..req_in
            };
            let denied_out = run_sandboxed(&req_out, audit_db)
                .map(|r| r.exit_code != Some(0) && !probe_out.exists())
                .unwrap_or(false);
            probes.push(SandboxCheckProbe {
                name: "seatbelt_write_outside_denied".into(),
                passed: denied_out,
                detail: if denied_out {
                    "write outside workspace denied".into()
                } else {
                    "write outside workspace unexpectedly succeeded".into()
                },
            });
        }
    }

    #[cfg(not(target_os = "macos"))]
    if let Some(db) = audit_db {
        let _ = db.append_sandbox_audit(&NewSandboxAudit {
            backend: status.backend.as_str().to_string(),
            mode: mode.as_str().to_string(),
            workspace_redacted: "<workspace>".to_string(),
            command_name: "self_check".to_string(),
            enforced: is_sandbox_enforced(mode) && status.backend_available,
            decision: if ws_res.is_ok() {
                "self_check_ok".to_string()
            } else {
                "self_check_failed".to_string()
            },
            exit_code: None,
            duration_ms: 0,
            detail_redacted: status.note.clone(),
        });
    }

    let ok = probes.iter().all(|p| p.passed);
    SandboxSelfCheckReport { ok, status, probes }
}

/// Phase S4-B live OS sandbox runner plugging `sandbox.rs` (macOS Seatbelt `enforce` /
/// Linux `bwrap` / Windows `WindowsGuard`) directly into `jeo_bot_bots::SandboxReplayVerifier`.
pub struct OrchSandboxRunner;

impl jeo_bot_bots::SkillSandboxRunner for OrchSandboxRunner {
    fn backend_name(&self) -> &'static str {
        detect_sandbox_status(SandboxPolicyMode::Enforce)
            .backend
            .as_str()
    }

    fn run_probe(
        &self,
        req: &jeo_bot_bots::ReplaySandboxRequest,
        audit_db: Option<&StateDb>,
    ) -> Result<jeo_bot_bots::ReplaySandboxOutcome, String> {
        let target_path = req.workspace.join(&req.check_filename);
        let safe_name = req.check_filename.replace('\'', "");
        #[cfg(unix)]
        let (program, args) = (
            "/bin/sh".to_string(),
            vec![
                "-c".to_string(),
                format!(
                    "cat '{}'",
                    target_path.display().to_string().replace('\'', "'\\''")
                ),
            ],
        );
        #[cfg(windows)]
        let (program, args) = (
            "cmd.exe".to_string(),
            vec!["/C".to_string(), format!("type \"{}\"", safe_name)],
        );
        let _ = (&target_path, &safe_name);

        let sb_req = SandboxRunRequest {
            mode: SandboxPolicyMode::Enforce,
            egress: SandboxEgressMode::Deny,
            workspace: req.workspace.clone(),
            jeo_bot_home: req.jeo_bot_home.clone(),
            user_home: req.user_home.clone(),
            program,
            args,
            env: BTreeMap::new(),
            timeout_secs: req.timeout_secs.max(5),
        };
        let res = run_sandboxed(&sb_req, audit_db).map_err(|e| e.to_string())?;
        Ok(jeo_bot_bots::ReplaySandboxOutcome {
            backend: res.backend.as_str().to_string(),
            enforced: res.enforced,
            exit_code: res.exit_code,
            timed_out: res.timed_out,
            duration_ms: res.duration_ms,
            stdout: res.stdout,
            stderr: res.stderr,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_tmp(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("jeo-sb-t-{label}-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn bwrap_argv_and_env_scrub_enforce_isolation() {
        let ws = Path::new("/tmp/ws-demo");
        let tmp = Path::new("/tmp/tmp-demo");
        let mut secrets = SecretDenySet::default();
        secrets.dirs.insert(PathBuf::from("/tmp/fake-aws"));
        let argv = build_bwrap_argv(
            ws,
            tmp,
            SandboxEgressMode::Deny,
            &secrets,
            "echo",
            &["hi".to_string()],
        )
        .unwrap();
        assert!(argv.contains(&"--unshare-pid".to_string()));
        assert!(argv.contains(&"--die-with-parent".to_string()));
        assert!(argv.contains(&"--unshare-net".to_string()));
        assert!(argv.contains(&"--ro-bind".to_string()));
        assert!(argv.contains(&"--bind".to_string()));
        assert!(argv.contains(&"--tmpfs".to_string()));

        let mut extra = BTreeMap::new();
        extra.insert("SAFE_FLAG".into(), "1".into());
        extra.insert("OPENAI_API_KEY".into(), "sk-secret".into());
        extra.insert("GITHUB_TOKEN".into(), "ghp_secret".into());
        extra.insert("LD_PRELOAD".into(), "/evil.so".into());
        let env = build_scrubbed_sandbox_env(&extra, tmp);
        assert_eq!(env.get("SAFE_FLAG").map(String::as_str), Some("1"));
        assert!(!env.contains_key("OPENAI_API_KEY"));
        assert!(!env.contains_key("GITHUB_TOKEN"));
        assert!(!env.contains_key("LD_PRELOAD"));
    }

    #[test]
    fn windows_guard_blocks_unc_root_and_secret_args() {
        assert!(is_unc_or_root_path(
            r"\\server\share",
            Path::new(r"\\server\share")
        ));
        assert!(is_unc_or_root_path(
            r"\\?\UNC\server\share",
            Path::new(r"\\?\UNC\server\share")
        ));
        assert!(is_unc_or_root_path(r"\\?\C:\", Path::new(r"\\?\C:\")));
        assert!(is_unc_or_root_path(r"C:\", Path::new(r"C:\")));
        assert!(is_unc_or_root_path("/", Path::new("/")));
        assert!(!is_unc_or_root_path(
            r"\\?\C:\Users\alice\ws",
            Path::new(r"\\?\C:\Users\alice\ws")
        ));
        assert!(!is_unc_or_root_path(
            r"C:\Users\alice\ws",
            Path::new(r"C:\Users\alice\ws")
        ));
        assert!(is_bwrap_env_unavailable_stderr(
            "bwrap: setting up uid map: Permission denied"
        ));
        assert!(!is_bwrap_env_unavailable_stderr("echo: command failed"));
        let mut secrets = SecretDenySet::default();
        secrets
            .files
            .insert(PathBuf::from("/home/u/.aws/credentials"));
        let err = check_windows_guard_args(
            &["cat /home/u/.aws/credentials".to_string()],
            &secrets,
            true,
        );
        assert!(matches!(err, Err(SandboxError::PolicyBlocked(_))));
        assert!(check_windows_guard_args(
            &["cat /home/u/.aws/credentials".to_string()],
            &secrets,
            false
        )
        .is_ok());
    }

    #[test]
    fn validate_workspace_accepts_real_temp_dir_on_all_platforms() {
        let root = mk_tmp("xplat-ws");
        let jh = root.join("jh");
        let uh = root.join("uh");
        let ws = root.join("workspace");
        fs::create_dir_all(&jh).unwrap();
        fs::create_dir_all(&uh).unwrap();
        fs::create_dir_all(&ws).unwrap();
        let val = validate_workspace_for_sandbox(&ws, &jh, Some(&uh)).unwrap();
        assert!(recheck_workspace_no_toctou(&val).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn macos_and_unix_workspace_symlink_toctou_and_case_checks() {
        use std::os::unix::fs::symlink;
        let root = mk_tmp("wsval");
        let jh = root.join("jh");
        let uh = root.join("uh");
        let ws = root.join("workspace");
        let link = root.join("ws-link");
        fs::create_dir_all(&jh).unwrap();
        fs::create_dir_all(&uh).unwrap();
        fs::create_dir_all(&ws).unwrap();
        symlink(&ws, &link).unwrap();

        assert!(validate_workspace_for_sandbox(&link, &jh, Some(&uh)).is_err());
        assert!(validate_workspace_for_sandbox(&root, &jh, Some(&uh)).is_err());
        let val = validate_workspace_for_sandbox(&ws, &jh, Some(&uh)).unwrap();
        assert!(recheck_workspace_no_toctou(&val).is_ok());

        // Replace workspace dir with symlink -> TOCTOU recheck refuses.
        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        fs::remove_dir_all(&val.canonical).unwrap();
        symlink(&other, &val.canonical).unwrap();
        assert!(recheck_workspace_no_toctou(&val).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_macos_seatbelt_enforce_all_four_proofs() {
        use std::os::unix::fs::symlink;
        let root = mk_tmp("seatbelt");
        let uh = root.join("iso-home");
        let jh = root.join("jeo-home");
        let ws = root.join("ws");
        let outside = root.join("outside");
        let dotfiles = uh.join("dotfiles");
        let aws_dir = uh.join(".aws");
        for d in [&uh, &jh, &ws, &outside, &dotfiles, &aws_dir] {
            fs::create_dir_all(d).unwrap();
        }
        let real_cred = dotfiles.join("aws-creds");
        fs::write(&real_cred, "TOP_SECRET_SYMLINK_CRED").unwrap();
        symlink(&real_cred, aws_dir.join("credentials")).unwrap();
        let state_db = jh.join("state.db");
        fs::write(&state_db, "SQLITE_SECRET_STATE").unwrap();

        let mk_req = |cmd: String| SandboxRunRequest {
            mode: SandboxPolicyMode::Enforce,
            egress: SandboxEgressMode::Deny,
            workspace: ws.clone(),
            jeo_bot_home: jh.clone(),
            user_home: Some(uh.clone()),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), cmd],
            env: BTreeMap::new(),
            timeout_secs: 10,
        };

        // (a) Write inside workspace succeeds.
        let ok_file = ws.join("allowed.txt");
        let ra = run_sandboxed(
            &mk_req(format!("echo inside > '{}'", ok_file.display())),
            None,
        )
        .unwrap();
        assert_eq!(ra.exit_code, Some(0), "stderr={}", ra.stderr);
        assert!(ra.enforced);
        assert!(ok_file.exists());

        // (b) Write outside workspace is denied.
        let bad_file = outside.join("denied.txt");
        let rb = run_sandboxed(
            &mk_req(format!("echo outside > '{}'", bad_file.display())),
            None,
        )
        .unwrap();
        assert_ne!(rb.exit_code, Some(0));
        assert!(!bad_file.exists());

        // (c) Reading symlinked secret target is denied.
        let rc = run_sandboxed(
            &mk_req(format!("cat '{}'", aws_dir.join("credentials").display())),
            None,
        )
        .unwrap();
        assert_ne!(rc.exit_code, Some(0));
        assert!(!rc.stdout.contains("TOP_SECRET_SYMLINK_CRED"));

        // (d) Reading $JEO_BOT_HOME/state.db is denied.
        let rd = run_sandboxed(&mk_req(format!("cat '{}'", state_db.display())), None).unwrap();
        assert_ne!(rd.exit_code, Some(0));
        assert!(!rd.stdout.contains("SQLITE_SECRET_STATE"));

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_apfs_case_and_nfc_nfd_workspace_paths_validate_and_run() {
        let root = mk_tmp("apfs");
        let uh = root.join("iso-home");
        let jh = root.join("jeo-home");
        let ws_nfc = root.join("caf\u{00e9}-ws");
        let ws_nfd = root.join("cafe\u{0301}-ws");
        let ws_case = root.join("CAF\u{00c9}-WS");
        for d in [&uh, &jh, &ws_nfc] {
            fs::create_dir_all(d).unwrap();
        }
        let v_nfc = validate_workspace_for_sandbox(&ws_nfc, &jh, Some(&uh)).unwrap();
        let v_nfd = validate_workspace_for_sandbox(&ws_nfd, &jh, Some(&uh)).unwrap();
        assert_eq!(v_nfc.prefix_inodes, v_nfd.prefix_inodes);

        // APFS default volumes are case-insensitive; skip case variant only if volume is case-sensitive.
        if ws_case.is_dir() {
            let v_case = validate_workspace_for_sandbox(&ws_case, &jh, Some(&uh)).unwrap();
            assert_eq!(v_nfc.prefix_inodes, v_case.prefix_inodes);
            let res = run_sandboxed(
                &SandboxRunRequest {
                    mode: SandboxPolicyMode::Enforce,
                    egress: SandboxEgressMode::Deny,
                    workspace: ws_case,
                    jeo_bot_home: jh.clone(),
                    user_home: Some(uh.clone()),
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), "echo apfs-ok > probe.txt".into()],
                    env: BTreeMap::new(),
                    timeout_secs: 10,
                },
                None,
            )
            .unwrap();
            assert_eq!(res.exit_code, Some(0), "stderr={}", res.stderr);
            assert!(ws_nfc.join("probe.txt").exists());
        }
        let _ = fs::remove_dir_all(&root);
    }
}
