//! D2: Safe OS `SandboxDriver` runtime execution (macOS Seatbelt `sandbox-exec` + Linux `bwrap`)
//! and Security Posture reporter. Zero `unsafe`.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    build_minimal_subprocess_env, build_security_posture, plan_sandbox_execution, redact_secrets,
    SandboxError, SandboxSpec,
};
use jeo_bot_store::{ensure_private_dir, random_hex, write_private_file, NewActivityEvent};
use jeo_bot_types::{SandboxDriverKind, SandboxEgressPolicy, SandboxMode, SecurityPostureReport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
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

struct TempProfileGuard(PathBuf);

impl Drop for TempProfileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn read_env_sandbox_mode() -> SandboxMode {
    std::env::var("JEO_BOT_SANDBOX_MODE")
        .ok()
        .and_then(|s| SandboxMode::from_str(&s).ok())
        .unwrap_or(SandboxMode::Off)
}

pub fn read_env_sandbox_egress() -> SandboxEgressPolicy {
    std::env::var("JEO_BOT_SANDBOX_EGRESS")
        .ok()
        .and_then(|s| SandboxEgressPolicy::from_str(&s).ok())
        .unwrap_or(SandboxEgressPolicy::LoopbackOnly)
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

pub fn run_sandboxed_command(
    spec: &SandboxSpec,
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<SandboxExecResult, SandboxError> {
    let plan = plan_sandbox_execution(spec, None)?;
    ensure_private_dir(&spec.temp_dir).map_err(|e| SandboxError::InvalidPath {
        path: spec.temp_dir.to_string_lossy().to_string(),
        reason: e.to_string(),
    })?;

    let mut _profile_guard: Option<TempProfileGuard> = None;
    let mut cmd = match (plan.driver, plan.binary.as_ref()) {
        (SandboxDriverKind::Seatbelt, Some(bin)) if plan.enforced => {
            let profile_txt = plan.profile_content.as_deref().unwrap_or("");
            let suffix = random_hex(6).unwrap_or_else(|_| "000000".into());
            let profile_path = spec.temp_dir.join(format!(".jeo-seatbelt-{suffix}.sb"));
            write_private_file(&profile_path, profile_txt.as_bytes()).map_err(|e| {
                SandboxError::InvalidPath {
                    path: profile_path.to_string_lossy().to_string(),
                    reason: e.to_string(),
                }
            })?;
            let mut c = Command::new(bin);
            c.arg("-f").arg(&profile_path).arg(program).args(args);
            _profile_guard = Some(TempProfileGuard(profile_path));
            c
        }
        (SandboxDriverKind::Bubblewrap, Some(bin)) if plan.enforced => {
            let mut c = Command::new(bin);
            c.args(&plan.args_prefix).arg(program).args(args);
            c
        }
        _ => {
            let mut c = Command::new(program);
            c.args(args);
            c
        }
    };

    cmd.env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        if dir.is_dir() {
            cmd.current_dir(dir);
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
        driver: plan.driver,
        enforced: plan.enforced,
        egress: spec.egress,
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        stdout: redact_secrets(&stdout).text,
        stderr: redact_secrets(&stderr).text,
        warning: plan.warning,
    })
}

impl BotOrchestrator {
    pub fn security_posture(
        &self,
        mode_override: Option<SandboxMode>,
        egress_override: Option<SandboxEgressPolicy>,
    ) -> SecurityPostureReport {
        let mode = mode_override.unwrap_or_else(read_env_sandbox_mode);
        let egress = egress_override.unwrap_or_else(read_env_sandbox_egress);
        build_security_posture(mode, egress, None)
    }

    pub fn sandbox_run(
        &self,
        workspace: &Path,
        mode: SandboxMode,
        egress: SandboxEgressPolicy,
        program: &str,
        args: &[String],
    ) -> Result<SandboxExecResult, BotsError> {
        let temp_dir = self.home.root.join("tmp-sandbox");
        let user_home = std::env::var_os("HOME").map(PathBuf::from);
        let spec = SandboxSpec {
            mode,
            egress,
            workspace: workspace.to_path_buf(),
            temp_dir,
            jeo_bot_home: self.home.root.clone(),
            user_home,
            extra_write_allow: Vec::new(),
        };
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let child_env = build_minimal_subprocess_env(&base_env);
        let res = run_sandboxed_command(
            &spec,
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

    #[test]
    fn seatbelt_live_blocks_credentials_and_outside_writes_allows_workspace() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-w45-seatbelt-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        let tmp = base.join("tmp");
        let home = base.join("jeo-home");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&tmp).unwrap();
        fs::create_dir_all(&home).unwrap();
        let creds = home.join("credentials.json");
        fs::write(&creds, "{\"secret\":\"DO_NOT_READ\"}").unwrap();
        fs::write(ws.join("ok.txt"), "hello-ws").unwrap();

        let spec = SandboxSpec {
            mode: SandboxMode::Enforce,
            egress: SandboxEgressPolicy::Deny,
            workspace: ws.clone(),
            temp_dir: tmp,
            jeo_bot_home: home.clone(),
            user_home: None,
            extra_write_allow: vec![],
        };
        let env: BTreeMap<String, String> = BTreeMap::new();

        // 1. Reading workspace succeeds
        let r_read = run_sandboxed_command(
            &spec,
            "/bin/cat",
            &[ws.join("ok.txt").to_string_lossy().to_string()],
            &env,
            Some(&ws),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(r_read.exit_code, Some(0), "stderr: {}", r_read.stderr);
        assert!(r_read.stdout.contains("hello-ws"));

        // 2. Writing inside workspace succeeds
        let r_write = run_sandboxed_command(
            &spec,
            "/bin/sh",
            &[
                "-c".into(),
                format!("echo wrote > '{}'", ws.join("out.txt").display()),
            ],
            &env,
            Some(&ws),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(r_write.exit_code, Some(0), "stderr: {}", r_write.stderr);
        assert!(ws.join("out.txt").exists());

        // 3. Reading temp $JEO_BOT_HOME/credentials.json fails with EPERM
        let r_cred = run_sandboxed_command(
            &spec,
            "/bin/cat",
            &[creds.to_string_lossy().to_string()],
            &env,
            Some(&ws),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_ne!(
            r_cred.exit_code,
            Some(0),
            "credentials.json must NOT be readable"
        );
        assert!(
            r_cred.stderr.contains("Operation not permitted"),
            "expected EPERM reading credentials.json, got: {}",
            r_cred.stderr
        );

        // 4. Writing outside workspace fails with EPERM
        let escape = base.join("escape.txt");
        let r_esc = run_sandboxed_command(
            &spec,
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
