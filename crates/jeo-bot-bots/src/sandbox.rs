//! D2: Safe OS `SandboxDriver` runtime execution (macOS Seatbelt `sandbox-exec -p` + Linux `bwrap`)
//! and honest Security Posture reporter. Zero `unsafe`.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    build_minimal_subprocess_env, build_security_posture, parse_env_sandbox_egress,
    parse_env_sandbox_mode, redact_secrets, SandboxError,
};
use jeo_bot_store::{prepare_sandboxed_command, NewActivityEvent};
use jeo_bot_types::{SandboxDriverKind, SandboxEgressPolicy, SandboxMode, SecurityPostureReport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxExecResult {
    pub driver: SandboxDriverKind,
    pub enforced: bool,
    pub egress: SandboxEgressPolicy,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub warning: Option<String>,
}

/// M6: Strict env mode parser (returns `Err` on unknown typo; NEVER silently falls back to `Off`).
pub fn read_env_sandbox_mode() -> Result<Option<SandboxMode>, SandboxError> {
    parse_env_sandbox_mode()
}

/// M6: Strict env egress parser (returns `Err` on unknown typo; NEVER silently falls back).
pub fn read_env_sandbox_egress() -> Result<SandboxEgressPolicy, SandboxError> {
    parse_env_sandbox_egress()
}

fn read_pipe_bounded<R: Read + Send + 'static>(
    mut r: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.min(4096));
        let mut chunk = [0u8; 2048];
        loop {
            match r.read(&mut chunk) {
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

fn kill_pgid(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[allow(clippy::too_many_arguments)]
pub fn run_sandboxed_command(
    mode: SandboxMode,
    egress: SandboxEgressPolicy,
    workspace: &Path,
    jeo_bot_home: &Path,
    extra_write_allow: &[std::path::PathBuf],
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<SandboxExecResult, SandboxError> {
    let prepared = prepare_sandboxed_command(
        mode,
        egress,
        workspace,
        jeo_bot_home,
        extra_write_allow,
        &[],
        program,
        args,
        env,
    )?;
    let _temp_guard = prepared.temp_dir_guard;

    let mut cmd = Command::new(&prepared.program);
    cmd.args(&prepared.args)
        .env_clear()
        .envs(&prepared.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        // M-1 + L-1: Always run inside the single pre-validated canonical workspace path
        // when `cwd` targets `workspace` (never re-resolving through a swapped symlink).
        let eff_dir = if mode != SandboxMode::Off && dir == workspace {
            prepared.workspace.as_path()
        } else {
            dir
        };
        if eff_dir.is_dir() {
            cmd.current_dir(eff_dir);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|e| SandboxError::DriverUnavailable {
        os: std::env::consts::OS.to_string(),
        reason: format!("spawn failed: {e}"),
    })?;
    let out_rx = child.stdout.take().map(|s| read_pipe_bounded(s, 32 * 1024));
    let err_rx = child.stderr.take().map(|s| read_pipe_bounded(s, 32 * 1024));
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    kill_pgid(&mut child);
                    break None;
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                kill_pgid(&mut child);
                break None;
            }
        }
    };
    kill_pgid(&mut child);
    let stdout = out_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
        .unwrap_or_default();
    let stderr = err_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
        .unwrap_or_default();

    Ok(SandboxExecResult {
        driver: prepared.plan.driver,
        enforced: prepared.plan.enforced,
        egress,
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        stdout: redact_secrets(&stdout).text,
        stderr: redact_secrets(&stderr).text,
        warning: prepared.plan.warning,
    })
}

impl BotOrchestrator {
    /// M-6: Fail-closed Space sandbox resolver (propagates DB errors, refuses unknown explicit spaces,
    /// and preserves `Enforce` even on archived spaces).
    pub fn resolve_space_sandbox_mode(
        &self,
        bot_slug: Option<&str>,
        space_slug: Option<&str>,
    ) -> Result<Option<SandboxMode>, BotsError> {
        jeo_bot_store::resolve_sandbox_mode_for_home(&self.home.root, bot_slug, space_slug)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))
    }

    /// L-2: Fail-closed Space sandbox resolver that also enforces the strictest mode of any
    /// space owning `workspace_paths` (matching hooks/plugins/AI CLI/ACP).
    pub fn resolve_space_sandbox_mode_for_workspace(
        &self,
        workspace_paths: &[&Path],
        bot_slug: Option<&str>,
        space_slug: Option<&str>,
    ) -> Result<Option<SandboxMode>, BotsError> {
        jeo_bot_store::resolve_sandbox_mode_for_workspace(
            &self.home.root,
            workspace_paths,
            bot_slug,
            space_slug,
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))
    }

    /// M10: Reports ACTUAL runtime sandbox posture separately from optional preview overrides.
    pub fn security_posture(
        &self,
        preview_mode: Option<SandboxMode>,
        preview_egress: Option<SandboxEgressPolicy>,
    ) -> SecurityPostureReport {
        let (runtime_mode, mode_err) = match read_env_sandbox_mode() {
            Ok(Some(m)) => (m, None),
            Ok(None) => (SandboxMode::Off, None),
            Err(e) => (SandboxMode::Off, Some(e.to_string())),
        };
        let (runtime_egress, egress_err) = match read_env_sandbox_egress() {
            Ok(e) => (e, None),
            Err(err) => (SandboxEgressPolicy::LoopbackOnly, Some(err.to_string())),
        };
        let env_config_error = match (mode_err, egress_err) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
        build_security_posture(
            runtime_mode,
            runtime_egress,
            preview_mode,
            preview_egress,
            env_config_error,
            None,
        )
    }

    pub fn sandbox_run(
        &self,
        workspace: &Path,
        mode: SandboxMode,
        egress: SandboxEgressPolicy,
        program: &str,
        args: &[String],
    ) -> Result<SandboxExecResult, BotsError> {
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let child_env = build_minimal_subprocess_env(&base_env);
        let res = run_sandboxed_command(
            mode,
            egress,
            workspace,
            &self.home.root,
            &[],
            program,
            args,
            &child_env,
            Some(workspace),
            Duration::from_secs(30),
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        if let Ok(db) = self.home.open_db() {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: None,
                actor: "owner".to_string(),
                category: "sandbox".to_string(),
                action: format!("run:{}", res.driver.as_str()),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: if res.enforced {
                    "allow"
                } else {
                    "quarantine_fence"
                }
                .to_string(),
                summary: format!(
                    "sandboxed run prog={program} mode={} egress={} exit={:?}",
                    mode.as_str(),
                    egress.as_str(),
                    res.exit_code
                ),
                receipt_hash: None,
            });
        }
        Ok(res)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use jeo_bot_store::random_hex;
    use std::fs;

    #[test]
    fn seatbelt_live_blocks_credentials_backups_and_outside_writes_allows_workspace_and_mktemp() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-w45-seatbelt-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        let home = base.join("jeo-home");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&home).unwrap();
        let creds = home.join("credentials.json");
        let backup = home.join("state.db.v6-backup-20261229");
        fs::write(&creds, "{\"secret\":\"DO_NOT_READ\"}").unwrap();
        fs::write(&backup, "BACKUP_SECRET").unwrap();
        fs::write(ws.join("ok.txt"), "hello-ws").unwrap();

        let env: BTreeMap<String, String> = BTreeMap::new();

        // 1. Workspace read + write + mktemp succeed (M8)
        let r_rw = run_sandboxed_command(
            SandboxMode::Enforce,
            SandboxEgressPolicy::Deny,
            &ws,
            &home,
            &[],
            "/bin/sh",
            &[
                "-c".into(),
                format!(
                    "cat '{}' && echo wrote > '{}' && case \"$TMPDIR\" in */jeo-sb-*) ;; *) echo \"bad TMPDIR=$TMPDIR\" >&2; exit 2;; esac && f=$(mktemp \"$TMPDIR/tmp.XXXXXX\") && echo tmp > \"$f\" && rm -f \"$f\"",
                    ws.join("ok.txt").display(),
                    ws.join("out.txt").display()
                ),
            ],
            &env,
            Some(&ws),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(r_rw.exit_code, Some(0), "stderr: {}", r_rw.stderr);
        assert!(r_rw.stdout.contains("hello-ws"));
        assert!(ws.join("out.txt").exists());

        // 2. Reading credentials.json AND backup DB fail with EPERM (M5)
        for sec in [&creds, &backup] {
            let r_cred = run_sandboxed_command(
                SandboxMode::Enforce,
                SandboxEgressPolicy::Deny,
                &ws,
                &home,
                &[],
                "/bin/cat",
                &[sec.to_string_lossy().to_string()],
                &env,
                Some(&ws),
                Duration::from_secs(5),
            )
            .unwrap();
            assert_ne!(
                r_cred.exit_code,
                Some(0),
                "{} must NOT be readable",
                sec.display()
            );
            assert!(
                r_cred.stderr.contains("Operation not permitted"),
                "expected EPERM for {}, got: {}",
                sec.display(),
                r_cred.stderr
            );
        }

        // 3. Writing outside workspace fails
        let escape = base.join("escape.txt");
        let r_esc = run_sandboxed_command(
            SandboxMode::Enforce,
            SandboxEgressPolicy::Deny,
            &ws,
            &home,
            &[],
            "/bin/sh",
            &["-c".into(), format!("echo x > '{}'", escape.display())],
            &env,
            Some(&ws),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_ne!(r_esc.exit_code, Some(0), "outside write must fail");
        assert!(!escape.exists());

        let _ = fs::remove_dir_all(&base);
    }
}
