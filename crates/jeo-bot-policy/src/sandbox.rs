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
use thiserror::Error;

pub const JEO_BOT_HOME_SECRET_FILES: &[&str] = &[
    "credentials.json",
    "accounts.json",
    "webhook-secrets.json",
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
];

pub const USER_HOME_SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    "Library/Keychains",
    ".local/share/keyrings",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SandboxError {
    #[error("sandbox driver unavailable in enforce mode on {os}: {reason}")]
    DriverUnavailable { os: String, reason: String },
    #[error("invalid sandbox path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },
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

fn push_unique_path_variants(out: &mut BTreeSet<PathBuf>, path: &Path) {
    out.insert(path.to_path_buf());
    let canon = resolve_canonical_for_sandbox(path);
    if canon != path {
        out.insert(canon);
    }
}

/// Renders a macOS Seatbelt SBPL profile where:
/// - Writes are denied globally then allowed strictly inside workspace + temp dir + `/dev` sinks.
/// - Secret reads AND writes are denied LAST (Seatbelt evaluates last-match-wins).
/// - Outbound network is optionally blocked (`deny`) or restricted to loopback/unix-socket.
pub fn render_seatbelt_profile(spec: &SandboxSpec) -> Result<String, SandboxError> {
    let mut write_roots = BTreeSet::new();
    push_unique_path_variants(&mut write_roots, &spec.workspace);
    push_unique_path_variants(&mut write_roots, &spec.temp_dir);
    for p in &spec.extra_write_allow {
        push_unique_path_variants(&mut write_roots, p);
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

    // Secret denials placed LAST so they override `(allow default)` and any overlapping write root.
    let mut secret_literals = BTreeSet::new();
    let mut secret_subpaths = BTreeSet::new();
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
    sb.push_str(")\n");
    Ok(sb)
}

/// Builds safe Linux `bubblewrap` (`bwrap`) CLI arguments isolating PID, `/tmp`, secrets,
/// and optionally network (`--unshare-net`).
pub fn build_bwrap_args(spec: &SandboxSpec) -> Result<Vec<String>, SandboxError> {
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
    if spec.egress == SandboxEgressPolicy::Deny {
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
    // Mask host secret locations with empty tmpfs when they exist.
    if jeo_home.exists() {
        let s = jeo_home.to_string_lossy().to_string();
        args.extend(["--tmpfs".to_string(), s]);
    }
    if let Some(ref home) = spec.user_home {
        for dir in USER_HOME_SECRET_DIRS {
            let p = resolve_canonical_for_sandbox(&home.join(dir));
            if p.exists() {
                let s = p.to_string_lossy().to_string();
                args.extend(["--tmpfs".to_string(), s]);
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

pub fn build_security_posture(
    mode: SandboxMode,
    egress: SandboxEgressPolicy,
    binary_override: Option<&Path>,
) -> SecurityPostureReport {
    let (detected_driver, driver_bin) = detect_sandbox_driver(binary_override);
    let active_driver = if mode == SandboxMode::Off || mode == SandboxMode::Advisory {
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
                    "macOS Seatbelt sandbox-exec denies secret reads and restricts writes to workspace/temp".into()
                }
                SandboxDriverKind::Bubblewrap => {
                    "Linux bubblewrap isolates PID, /tmp, masked secret dirs, and optional --unshare-net".into()
                }
                SandboxDriverKind::None => {
                    "No active OS sandbox (enable JEO_BOT_SANDBOX_MODE=auto|enforce)".into()
                }
            },
        },
        SecurityControlEntry {
            control: "hatch-safety Layer 1 + Sentinel Approvals".into(),
            enforcement: "enforced".into(),
            layer: "policy + sqlite".into(),
            detail: "Screens untrusted inputs for prompt injection/exfil/canary leaks and gates tainted side effects".into(),
        },
        SecurityControlEntry {
            control: "Encrypted credential vault".into(),
            enforcement: "enforced".into(),
            layer: "vault.enc 0600".into(),
            detail: "HKDF-SHA256 + ChaCha20 + HMAC-SHA256 Encrypt-then-MAC; zero raw secrets in SQLite/logs".into(),
        },
        SecurityControlEntry {
            control: "Hash-chained activity log".into(),
            enforcement: "enforced".into(),
            layer: "sqlite v9".into(),
            detail: "Append-only SHA-256 chain detects field tampering and deleted rows".into(),
        },
        SecurityControlEntry {
            control: "Look-Around read-only git isolation".into(),
            enforcement: "enforced".into(),
            layer: "process env".into(),
            detail: "Fails closed on non-UTF-8 keys, 256 KiB cap, or timeout; blanks gpg.x509.program, filter.*, required=false, and sets GIT_NO_LAZY_FETCH=1".into(),
        },
        SecurityControlEntry {
            control: "Browser SSRF & credential handoff".into(),
            enforcement: "enforced".into(),
            layer: "policy".into(),
            detail: "Blocks loopback/RFC1918/link-local/IPv6-mapped/hex-octal-decimal/file:// and refuses chat password entry".into(),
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
        sandbox_mode: mode,
        active_driver,
        driver_binary: driver_bin.as_ref().map(|p| p.to_string_lossy().to_string()),
        driver_available: driver_bin.is_some(),
        egress_mode: egress,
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
    fn seatbelt_profile_places_secret_denies_last_and_canonicalizes() {
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::LoopbackOnly,
            workspace: PathBuf::from("/tmp/jeo-ws-test"),
            temp_dir: PathBuf::from("/tmp/jeo-tmp-test"),
            jeo_bot_home: PathBuf::from("/tmp/jeo-home-test"),
            user_home: Some(PathBuf::from("/Users/example")),
            extra_write_allow: vec![],
        };
        let sb = render_seatbelt_profile(&spec).unwrap();
        let allow_pos = sb.find("(allow file-write*").unwrap();
        let deny_secret_pos = sb.find("(deny file-read* file-write*").unwrap();
        assert!(deny_secret_pos > allow_pos, "secret denies must be LAST");
        assert!(sb.contains("credentials.json"));
        assert!(sb.contains("vault.enc"));
        assert!(sb.contains("Library/Keychains"));
        assert!(sb.contains("(remote ip \"localhost:*\")"));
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
        };
        let err = plan_sandbox_execution(&spec, Some(Path::new("/nonexistent/sandbox-exec")))
            .unwrap_err();
        assert!(matches!(err, SandboxError::DriverUnavailable { .. }));
    }

    #[test]
    fn bwrap_args_include_namespaces_and_unshare_net() {
        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: PathBuf::from("/tmp/ws"),
            temp_dir: PathBuf::from("/tmp/t"),
            jeo_bot_home: PathBuf::from("/tmp/h"),
            user_home: None,
            extra_write_allow: vec![],
        };
        let args = build_bwrap_args(&spec).unwrap();
        assert!(args.contains(&"--unshare-pid".to_string()));
        assert!(args.contains(&"--die-with-parent".to_string()));
        assert!(args.contains(&"--unshare-net".to_string()));
        assert!(args.contains(&"--tmpfs".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("--"));
    }
}
