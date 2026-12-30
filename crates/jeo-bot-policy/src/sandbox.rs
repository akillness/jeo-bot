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
    "webhook-secrets.json",
    "webhook-secrets.lock",
    "daemon.token",
    "state.db",
    "state.db-wal",
    "state.db-shm",
    "kg.db",
    "kg.db-wal",
    "kg.db-shm",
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

/// M6: Strictly parses `JEO_BOT_SANDBOX_EGRESS` (unset/empty -> `LoopbackOnly`; typo -> `Err`).
pub fn parse_env_sandbox_egress() -> Result<SandboxEgressPolicy, SandboxError> {
    match std::env::var("JEO_BOT_SANDBOX_EGRESS") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(SandboxEgressPolicy::LoopbackOnly)
            } else {
                SandboxEgressPolicy::from_str(trimmed).map_err(|e| {
                    SandboxError::InvalidConfig(format!("JEO_BOT_SANDBOX_EGRESS: {e}"))
                })
            }
        }
        Err(_) => Ok(SandboxEgressPolicy::LoopbackOnly),
    }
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

/// M7: Refuses any workspace/worktree path equal to or containing `$JEO_BOT_HOME`
/// so a sandboxed child cannot rename the parent directory to bypass path denies.
pub fn validate_workspace_not_containing_home(
    workspace: &Path,
    jeo_bot_home: &Path,
) -> Result<(), SandboxError> {
    let c_ws = resolve_canonical_for_sandbox(workspace);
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
    Ok(())
}

/// M8: Detects a linked git worktree (`.git` regular file with `gitdir: <path>`) and returns
/// targeted read/write directories (`<gitdir>` and `<commondir>/{objects,refs,logs,packed-refs}`)
/// so `git add` and `git commit` succeed under `Enforce`. Never returns a path containing `jeo_bot_home`.
pub fn detect_git_linked_worktree_write_paths(
    workspace: &Path,
    jeo_bot_home: &Path,
) -> Vec<PathBuf> {
    let dot_git = workspace.join(".git");
    let Ok(meta) = fs::symlink_metadata(&dot_git) else {
        return Vec::new();
    };
    if !meta.is_file() {
        return Vec::new();
    }
    let Ok(raw) = fs::read_to_string(&dot_git) else {
        return Vec::new();
    };
    let Some(gd_raw) = raw
        .lines()
        .find_map(|l| l.trim().strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Vec::new();
    };
    let gd_path = if Path::new(gd_raw).is_absolute() {
        PathBuf::from(gd_raw)
    } else {
        workspace.join(gd_raw)
    };
    let canon_gd = resolve_canonical_for_sandbox(&gd_path);
    let canon_home = resolve_canonical_for_sandbox(jeo_bot_home);
    let mut out = Vec::new();
    if !canon_home.starts_with(&canon_gd) && canon_gd.is_dir() {
        out.push(canon_gd.clone());
    }
    let commondir_file = canon_gd.join("commondir");
    if let Ok(cd_raw) = fs::read_to_string(&commondir_file) {
        let cd_t = cd_raw.trim();
        if !cd_t.is_empty() {
            let cd_path = if Path::new(cd_t).is_absolute() {
                PathBuf::from(cd_t)
            } else {
                canon_gd.join(cd_t)
            };
            let canon_cd = resolve_canonical_for_sandbox(&cd_path);
            for sub in ["objects", "refs", "logs", "packed-refs"] {
                let p = canon_cd.join(sub);
                if p.exists() && !canon_home.starts_with(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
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

fn push_unique_path_variants(out: &mut BTreeSet<PathBuf>, path: &Path) {
    out.insert(path.to_path_buf());
    let canon = resolve_canonical_for_sandbox(path);
    if canon != path {
        out.insert(canon);
    }
}

/// Renders a macOS Seatbelt SBPL profile (passed inline via `sandbox-exec -p`, zero `.sb` files):
/// - Rejects any workspace containing `$JEO_BOT_HOME` (`M7`).
/// - Writes are denied globally then allowed strictly inside workspace + per-run temp dir + literal sinks.
/// - Secret reads/writes (including backups like `state.db.*`, `kg.db.*`, `vault.*`, `activity.*`,
///   `spaces/*/browser-profile`, `.config/gh`, `.netrc`, `.npmrc`, `.pypirc`, `.docker/config.json`)
///   and Keychain Mach services are denied LAST (Seatbelt evaluates last-match-wins).
pub fn render_seatbelt_profile(spec: &SandboxSpec) -> Result<String, SandboxError> {
    validate_workspace_not_containing_home(&spec.workspace, &spec.jeo_bot_home)?;

    let mut write_roots = BTreeSet::new();
    push_unique_path_variants(&mut write_roots, &spec.workspace);
    push_unique_path_variants(&mut write_roots, &spec.temp_dir);
    for p in &spec.extra_write_allow {
        push_unique_path_variants(&mut write_roots, p);
    }
    let mut write_literals = BTreeSet::new();
    for p in &spec.extra_write_literal_files {
        push_unique_path_variants(&mut write_literals, p);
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
    sb.push_str("(allow file-write*\n");
    for clause in allow_write_clauses {
        sb.push_str("  ");
        sb.push_str(&clause);
        sb.push('\n');
    }
    sb.push_str(")\n");

    // Egress policy
    match spec.egress {
        SandboxEgressPolicy::Deny => {
            sb.push_str("(deny network-outbound)\n");
        }
        SandboxEgressPolicy::LoopbackOnly => {
            sb.push_str("(deny network-outbound)\n");
            sb.push_str(
                "(allow network-outbound (remote ip \"localhost:*\") (remote unix-socket))\n",
            );
        }
        SandboxEgressPolicy::Allow => {}
    }

    // M5: Block macOS Keychain IPC services
    sb.push_str(
        "(deny mach-lookup\n  (global-name \"com.apple.SecurityServer\")\n  (global-name \"com.apple.securityd\")\n  (global-name \"com.apple.security.agent\")\n  (global-name \"com.apple.security.agent.login\")\n  (global-name \"com.apple.securityd.xpc\")\n)\n",
    );

    // Secret denials placed LAST so they override `(allow default)` and any overlapping write root.
    let mut secret_literals = BTreeSet::new();
    let mut secret_subpaths = BTreeSet::new();
    let mut home_variants = BTreeSet::new();
    push_unique_path_variants(&mut home_variants, &spec.jeo_bot_home);

    for file in JEO_BOT_HOME_SECRET_FILES {
        let raw = spec.jeo_bot_home.join(file);
        push_unique_path_variants(&mut secret_literals, &raw);
        push_unique_path_variants(&mut secret_subpaths, &raw);
    }
    if let Some(ref home) = spec.user_home {
        for dir in USER_HOME_SECRET_DIRS {
            let raw = home.join(dir);
            push_unique_path_variants(&mut secret_subpaths, &raw);
        }
        for file in USER_HOME_SECRET_FILES {
            let raw = home.join(file);
            push_unique_path_variants(&mut secret_literals, &raw);
            push_unique_path_variants(&mut secret_subpaths, &raw);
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
        sb.push_str(&format!("  (regex #\"^{re_base}/state\\.db.*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/kg\\.db.*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/vault\\..*$\")\n"));
        sb.push_str(&format!("  (regex #\"^{re_base}/activity.*$\")\n"));
        sb.push_str(&format!(
            "  (regex #\"^{re_base}/spaces/[^/]+/browser-profile(/.*)?$\")\n"
        ));
    }
    sb.push_str(")\n");

    // When running headless Chrome/Chromium with its own per-Space `browser-profile`
    // as the workspace, re-allow ONLY that exact directory after the cross-space deny
    // (last-match-wins in SBPL) while keeping all other spaces' profiles & secret files denied.
    let canon_ws = resolve_canonical_for_sandbox(&spec.workspace);
    let canon_home = resolve_canonical_for_sandbox(&spec.jeo_bot_home);
    let canon_spaces = canon_home.join("spaces");
    let ws_is_own_browser_profile = canon_ws.starts_with(&canon_spaces)
        && canon_ws.file_name().is_some_and(|n| n == "browser-profile")
        && canon_ws.parent().and_then(|p| p.parent()) == Some(canon_spaces.as_path());
    if ws_is_own_browser_profile {
        let mut own_bp_variants = BTreeSet::new();
        push_unique_path_variants(&mut own_bp_variants, &spec.workspace);
        sb.push_str("(allow file-read* file-write*\n");
        for p in &own_bp_variants {
            let esc = validate_and_escape_sbpl_path(p)?;
            sb.push_str(&format!("  (subpath \"{esc}\")\n"));
        }
        sb.push_str(")\n");
    }
    Ok(sb)
}

fn collect_existing_jeo_secret_files_and_profiles(jeo_home: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files = Vec::new();
    let mut profile_dirs = Vec::new();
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
                        | "webhook-secrets.json"
                        | "webhook-secrets.lock"
                        | "daemon.token"
                );
            if is_secret && p.is_file() {
                files.push(p);
            }
        }
    }
    let spaces_dir = jeo_home.join("spaces");
    if let Ok(spaces) = fs::read_dir(&spaces_dir) {
        for sp in spaces.flatten() {
            let bp = sp.path().join("browser-profile");
            if bp.is_dir() {
                profile_dirs.push(bp);
            }
        }
    }
    (files, profile_dirs)
}

/// Builds safe Linux `bubblewrap` (`bwrap`) CLI arguments isolating PID, `/tmp`, secrets,
/// and network (`--unshare-net` for both `Deny` AND `LoopbackOnly`, M9).
pub fn build_bwrap_args(spec: &SandboxSpec) -> Result<Vec<String>, SandboxError> {
    validate_workspace_not_containing_home(&spec.workspace, &spec.jeo_bot_home)?;
    let ws = resolve_canonical_for_sandbox(&spec.workspace);
    let tmp = resolve_canonical_for_sandbox(&spec.temp_dir);
    let jeo_home = resolve_canonical_for_sandbox(&spec.jeo_bot_home);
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

    if let Some(ref home) = spec.user_home {
        for dir in USER_HOME_SECRET_DIRS {
            let p = resolve_canonical_for_sandbox(&home.join(dir));
            if p.exists() {
                args.extend(["--tmpfs".to_string(), p.to_string_lossy().to_string()]);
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
            layer: "sqlite v9 + activity-head.json".into(),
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
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let allow_pos = sb.find("(allow file-write*").unwrap();
        let deny_secret_pos = sb.find("(deny file-read* file-write*").unwrap();
        assert!(deny_secret_pos > allow_pos, "secret denies must be LAST");
        assert!(sb.contains("credentials.json"));
        assert!(sb.contains("state\\.db.*"));
        assert!(sb.contains("vault\\..*"));
        assert!(sb.contains("browser-profile"));
        assert!(sb.contains(".config/gh"));
        assert!(sb.contains(".netrc"));
        assert!(sb.contains("com.apple.SecurityServer"));
        assert!(sb.contains("(remote ip \"localhost:*\")"));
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
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let canon_own = resolve_canonical_for_sandbox(&own_bp);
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
}
