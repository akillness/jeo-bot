//! Structured orchestrator runtime: runs, tasks, supervised workers with POSIX PGID
//! isolation, 3-verdict liveness (`live | exited | unverifiable`), 3-failure circuit
//! breaker escalation, depth cap 4, and 9-kind Agent Mail with group targeting.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    build_bot_child_env, classify_liveness, evaluate_start_failure_circuit, parse_mail_target,
    redact_secrets, redact_secrets_and_pii, validate_delegation_depth, CircuitDecision,
    ProbeOutcome, MAX_CONSECUTIVE_START_FAILURES, MAX_DELEGATION_DEPTH,
};
use jeo_bot_store::{now_iso, random_hex, NewAgentMailInput};
use jeo_bot_types::{
    AgentMail, AgentMailKind, ItemState, LivenessVerdict, MailPriority, MailTarget, OrchRun,
    OrchRunStatus, OrchTask, OrchTaskStatus, WorkerDispatch, WorkerDispatchState,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const WORKER_PREVIEW_MAX_BYTES: usize = 2048;
const WORKER_LOG_CAPTURE_MAX_BYTES: usize = 64 * 1024;
const STALE_STARTING_TIMEOUT_SECS: i64 = 60;

fn is_stale_starting(started_at: &str, max_age_secs: i64) -> bool {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(started_at) else {
        return false;
    };
    let age_secs = chrono::Utc::now()
        .signed_duration_since(parsed.with_timezone(&chrono::Utc))
        .num_seconds();
    age_secs >= max_age_secs
}

#[derive(Debug, Clone, Default)]
pub struct WorkerStartRequest {
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub parent_dispatch_id: Option<String>,
    pub bot_slug: String,
    pub agent: Option<String>,
    pub command: String,
    pub worktree_id: Option<String>,
    pub worktree_path: String,
    pub item_id: Option<u64>,
    pub prompt: Option<String>,
    pub session_id: Option<String>,
    pub space_slug: Option<String>,
    pub confirm_owner: bool,
    pub dry_run: bool,
    pub wait: bool,
    pub force_supersede: bool,
    pub force_spawn_fail_for_test: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerStopResult {
    pub dispatch: WorkerDispatch,
    pub signal_sent: bool,
    pub already_exited: bool,
}

#[derive(Debug, Clone)]
pub struct MailSendRequest {
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub dispatch_id: Option<String>,
    pub item_id: Option<u64>,
    pub thread_id: Option<String>,
    pub reply_to_id: Option<u64>,
    pub from_addr: String,
    pub to_addr: String,
    pub kind: AgentMailKind,
    pub priority: MailPriority,
    pub subject: String,
    pub body: String,
    pub payload_json: Option<String>,
    pub chat: Option<String>,
}

fn is_esrch_stderr(stderr: &[u8]) -> bool {
    let msg = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    msg.contains("no such process") || msg.contains("esrch")
}

fn is_eperm_stderr(stderr: &[u8]) -> bool {
    let msg = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    msg.contains("operation not permitted")
        || msg.contains("permission denied")
        || msg.contains("eperm")
}

fn resolve_kill_bin() -> &'static str {
    if Path::new("/bin/kill").is_file() {
        "/bin/kill"
    } else if Path::new("/usr/bin/kill").is_file() {
        "/usr/bin/kill"
    } else {
        "kill"
    }
}

fn resolve_ps_bin() -> &'static str {
    if Path::new("/bin/ps").is_file() {
        "/bin/ps"
    } else if Path::new("/usr/bin/ps").is_file() {
        "/usr/bin/ps"
    } else {
        "ps"
    }
}

/// Safe zero-`unsafe` lookup of the caller's own POSIX process group ID.
#[cfg(unix)]
pub fn current_process_pgid() -> Option<u32> {
    let pid_s = std::process::id().to_string();
    #[cfg(feature = "test-loopback")]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let out = Command::new(resolve_ps_bin())
        .env("LC_ALL", "C")
        .args(["-o", "pgid=", "-p", &pid_s])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&p| p > 0)
}

#[cfg(not(unix))]
pub fn current_process_pgid() -> Option<u32> {
    None
}

/// Safe zero-`unsafe` lookup of a process start-time signature (`ps -o lstart= -p <pid>`)
/// to detect PID reuse before sending signals.
#[cfg(unix)]
pub fn read_process_start_time(pid: u32) -> Option<String> {
    if pid == 0 || pid > i32::MAX as u32 {
        return None;
    }
    let pid_s = pid.to_string();
    #[cfg(feature = "test-loopback")]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let out = Command::new(resolve_ps_bin())
        .env("LC_ALL", "C")
        .args(["-o", "lstart=", "-p", &pid_s])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sig = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!sig.is_empty()).then_some(sig)
}

#[cfg(not(unix))]
pub fn read_process_start_time(_pid: u32) -> Option<String> {
    None
}

/// Safe zero-`unsafe` check whether a PID is currently in zombie (`Z`) state.
#[cfg(unix)]
fn is_pid_zombie(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    let pid_s = pid.to_string();
    #[cfg(feature = "test-loopback")]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let Ok(out) = Command::new(resolve_ps_bin())
        .env("LC_ALL", "C")
        .args(["-o", "stat=", "-p", &pid_s])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    out.status.success() && String::from_utf8_lossy(&out.stdout).trim().starts_with('Z')
}

#[cfg(not(unix))]
fn is_pid_zombie(_pid: u32) -> bool {
    false
}

/// Safe zero-`unsafe` check whether every remaining member of `pgid` is a zombie (or none remain).
/// On macOS, signalling a PGID containing only unreaped zombies returns `EPERM` instead of `ESRCH`.
#[cfg(unix)]
fn pgid_has_only_zombies_or_none(pgid: u32) -> Option<bool> {
    if pgid <= 1 || pgid > i32::MAX as u32 {
        return None;
    }
    #[cfg(feature = "test-loopback")]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let out = Command::new(resolve_ps_bin())
        .env("LC_ALL", "C")
        .args(["-ax", "-o", "pgid=,stat="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut only_zombies = true;
    for line in text.lines() {
        let mut cols = line.split_whitespace();
        let (Some(pg_s), Some(stat_s)) = (cols.next(), cols.next()) else {
            continue;
        };
        if pg_s.parse::<u32>() == Ok(pgid) && !stat_s.starts_with('Z') {
            only_zombies = false;
            break;
        }
    }
    Some(only_zombies)
}

#[cfg(not(unix))]
fn pgid_has_only_zombies_or_none(_pgid: u32) -> Option<bool> {
    None
}

/// Safe zero-`unsafe` POSIX process-group signal helper (`kill -s <SIG> -- -<pgid>`).
/// Refuses invalid PGIDs (`<= 1`, `> i32::MAX`) and the caller's own process group (H2).
/// Returns `Ok(true)` when the signal was delivered or the group already exited (ESRCH),
/// `Ok(false)` when refused as unsafe/invalid, and `Err` on permission or spawn error.
#[cfg(unix)]
pub fn signal_process_group_esrch(pgid: u32, signal: &str) -> Result<bool, String> {
    if pgid <= 1 || pgid > i32::MAX as u32 {
        return Ok(false);
    }
    let self_pid = std::process::id();
    let self_pgid =
        current_process_pgid().ok_or_else(|| "cannot_verify_caller_pgid".to_string())?;
    if pgid == self_pgid || pgid == self_pid {
        return Ok(false);
    }
    let kill_bin = resolve_kill_bin();
    let neg_pgid = format!("-{pgid}");
    let output = {
        #[cfg(feature = "test-loopback")]
        let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        Command::new(kill_bin)
            .env("LC_ALL", "C")
            .args(["-s", signal, "--", &neg_pgid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
    }
    .map_err(|e| format!("failed to invoke kill: {e}"))?;
    if output.status.success() || is_esrch_stderr(&output.stderr) {
        return Ok(true);
    }
    // Fallback without `--` for strict POSIX kill implementations.
    let output2 = {
        #[cfg(feature = "test-loopback")]
        let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        Command::new(kill_bin)
            .env("LC_ALL", "C")
            .args(["-s", signal, &neg_pgid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
    }
    .map_err(|e| format!("failed to invoke kill fallback: {e}"))?;
    if output2.status.success() || is_esrch_stderr(&output2.stderr) {
        return Ok(true);
    }
    if is_eperm_stderr(&output2.stderr) {
        if pgid_has_only_zombies_or_none(pgid) == Some(true) {
            return Ok(true);
        }
        return Err("permission_denied".to_string());
    }
    Err(String::from_utf8_lossy(&output2.stderr).trim().to_string())
}

#[cfg(not(unix))]
pub fn signal_process_group_esrch(_pgid: u32, _signal: &str) -> Result<bool, String> {
    Err("process_group_signal_unsupported".to_string())
}

/// 3-verdict liveness probe over an entire POSIX process group (`kill -s 0 -- -<pgid>`).
#[cfg(unix)]
pub fn probe_pgid_liveness(pgid: u32) -> (LivenessVerdict, String) {
    if pgid <= 1 || pgid > i32::MAX as u32 {
        let (v, r) = classify_liveness(&ProbeOutcome::ProbeError("invalid_pgid".to_string()));
        return (v, format!("{r}:invalid_pgid"));
    }
    let kill_bin = resolve_kill_bin();
    let neg_pgid = format!("-{pgid}");
    let run_probe = |with_sep: bool| {
        let mut cmd = Command::new(kill_bin);
        cmd.env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if with_sep {
            cmd.args(["-s", "0", "--", &neg_pgid]);
        } else {
            cmd.args(["-s", "0", &neg_pgid]);
        }
        #[cfg(feature = "test-loopback")]
        let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        cmd.output()
    };
    let output = match run_probe(true) {
        Ok(out) => out,
        Err(e) => {
            let (v, r) = classify_liveness(&ProbeOutcome::ProbeError(e.to_string()));
            return (v, format!("{r}:{e}"));
        }
    };
    if output.status.success() {
        return (LivenessVerdict::Live, "pgid_alive".to_string());
    }
    if is_esrch_stderr(&output.stderr) {
        return (LivenessVerdict::Exited, "process_esrch".to_string());
    }
    if is_eperm_stderr(&output.stderr) {
        if pgid_has_only_zombies_or_none(pgid) == Some(true) {
            return (LivenessVerdict::Exited, "process_zombie_exited".to_string());
        }
        return (
            LivenessVerdict::Unverifiable,
            "permission_denied".to_string(),
        );
    }
    match run_probe(false) {
        Ok(out2) if out2.status.success() => (LivenessVerdict::Live, "pgid_alive".to_string()),
        Ok(out2) if is_esrch_stderr(&out2.stderr) => {
            (LivenessVerdict::Exited, "process_esrch".to_string())
        }
        Ok(out2) if is_eperm_stderr(&out2.stderr) => {
            if pgid_has_only_zombies_or_none(pgid) == Some(true) {
                (LivenessVerdict::Exited, "process_zombie_exited".to_string())
            } else {
                (
                    LivenessVerdict::Unverifiable,
                    "permission_denied".to_string(),
                )
            }
        }
        Ok(out2) => {
            let msg = String::from_utf8_lossy(&out2.stderr).trim().to_string();
            let (v, r) = classify_liveness(&ProbeOutcome::ProbeError(msg.clone()));
            (
                v,
                if msg.is_empty() {
                    r.to_string()
                } else {
                    format!("{r}:{msg}")
                },
            )
        }
        Err(e) => {
            let (v, r) = classify_liveness(&ProbeOutcome::ProbeError(e.to_string()));
            (v, format!("{r}:{e}"))
        }
    }
}

#[cfg(not(unix))]
pub fn probe_pgid_liveness(_pgid: u32) -> (LivenessVerdict, String) {
    (
        LivenessVerdict::Unverifiable,
        "probe_error:non_unix".to_string(),
    )
}

/// 3-verdict liveness probe for a `WorkerDispatch`: probes the entire process group
/// AND validates `proc_start_time` against PID reuse when the leader is alive (H7).
pub fn probe_worker_liveness(w: &WorkerDispatch) -> (LivenessVerdict, String) {
    let leader_pid = w.pid.filter(|&p| p > 0);
    let pgid = w.pgid.or(leader_pid);
    let Some(pgid_val) = pgid.filter(|&p| p > 0) else {
        let (v, r) = classify_liveness(&ProbeOutcome::ProbeError("missing_pid".to_string()));
        return (v, format!("{r}:missing_pid"));
    };
    let (leader_verdict, leader_reason) = probe_pid_liveness(leader_pid, false);
    if leader_verdict == LivenessVerdict::Unverifiable {
        return (leader_verdict, leader_reason);
    }
    if leader_verdict == LivenessVerdict::Live && !leader_pid.is_some_and(is_pid_zombie) {
        if let (Some(pid), Some(recorded)) = (leader_pid, w.proc_start_time.as_ref()) {
            match read_process_start_time(pid) {
                Some(ref current) if current == recorded => {}
                Some(_) => {
                    return (
                        LivenessVerdict::Unverifiable,
                        "pid_reused_lstart_mismatch".to_string(),
                    );
                }
                None => {
                    // Process may have just exited between kill -0 and ps; re-check PGID below.
                }
            }
        }
        return (LivenessVerdict::Live, "process_alive".to_string());
    }
    // Leader exited (ESRCH): probe the full PGID so surviving descendants keep worker Live (H7).
    let (pg_verdict, pg_reason) = probe_pgid_liveness(pgid_val);
    match pg_verdict {
        LivenessVerdict::Live => (LivenessVerdict::Live, "pgid_descendants_alive".to_string()),
        other => (other, pg_reason),
    }
}

/// 3-verdict liveness probe (`Live | Exited | Unverifiable`).
/// Any error, permission failure, missing PID, or remote contact gap yields `Unverifiable`.
pub fn probe_pid_liveness(pid: Option<u32>, remote_unreachable: bool) -> (LivenessVerdict, String) {
    if remote_unreachable {
        let (v, r) = classify_liveness(&ProbeOutcome::RemoteUnreachable);
        return (v, r.to_string());
    }
    let Some(pid_val) = pid.filter(|&p| p > 0) else {
        let (v, r) = classify_liveness(&ProbeOutcome::ProbeError("missing_pid".to_string()));
        return (v, format!("{r}:missing_pid"));
    };
    #[cfg(unix)]
    {
        let kill_bin = resolve_kill_bin();
        let pid_s = pid_val.to_string();
        let output = {
            #[cfg(feature = "test-loopback")]
            let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                .write()
                .unwrap_or_else(|e| e.into_inner());
            Command::new(kill_bin)
                .env("LC_ALL", "C")
                .args(["-0", &pid_s])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
        };
        let output = match output {
            Ok(out) => out,
            Err(e) => {
                let (v, r) = classify_liveness(&ProbeOutcome::ProbeError(e.to_string()));
                return (v, format!("{r}:{e}"));
            }
        };
        if output.status.success() {
            let (v, r) = classify_liveness(&ProbeOutcome::ProcessAlive);
            (v, r.to_string())
        } else if is_esrch_stderr(&output.stderr) {
            let (v, r) = classify_liveness(&ProbeOutcome::ProcessNotFound);
            (v, r.to_string())
        } else if is_eperm_stderr(&output.stderr) {
            let (v, r) = classify_liveness(&ProbeOutcome::PermissionDenied);
            (v, r.to_string())
        } else {
            let msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let (v, r) = classify_liveness(&ProbeOutcome::ProbeError(msg.clone()));
            (
                v,
                if msg.is_empty() {
                    r.to_string()
                } else {
                    format!("{r}:{msg}")
                },
            )
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid_val;
        let (v, r) = classify_liveness(&ProbeOutcome::ProbeError("non_unix".to_string()));
        (v, format!("{r}:non_unix"))
    }
}

fn read_preview_file(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; WORKER_PREVIEW_MAX_BYTES];
    let n = f.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    buf.truncate(n);
    let raw = String::from_utf8_lossy(&buf);
    Some(redact_secrets_and_pii(&raw).text)
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    let existed = dir.exists();
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !existed {
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        } else if let Ok(meta) = fs::metadata(dir) {
            // Ensure JEO_BOT_HOME/workers is never world- or group-readable (L5).
            if meta.permissions().mode() & 0o077 != 0 {
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
        }
    }
    Ok(())
}

fn open_private_log_file(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = OpenOptions::new();
    opts.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(f)
}

fn write_private_redacted_log(path: &Path, raw: &[u8]) -> Option<String> {
    let txt = String::from_utf8_lossy(raw);
    let scrubbed = redact_secrets_and_pii(&txt).text;
    if let Ok(mut f) = open_private_log_file(path) {
        let _ = f.write_all(scrubbed.as_bytes());
    }
    if scrubbed.trim().is_empty() {
        None
    } else {
        Some(scrubbed.chars().take(WORKER_PREVIEW_MAX_BYTES).collect())
    }
}

/// N4: atomic post-exit log scrub via sibling 0600 temp file + rename (never truncates in place).
fn scrub_log_file_in_place(path: &Path) {
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    let raw = String::from_utf8_lossy(&bytes);
    let scrubbed = redact_secrets_and_pii(&raw).text;
    if scrubbed != raw {
        let tmp_path = path.with_extension(format!(
            "{}.scrub.{}",
            path.extension().and_then(|e| e.to_str()).unwrap_or("log"),
            std::process::id()
        ));
        let wrote = open_private_log_file(&tmp_path).and_then(|mut f| {
            f.write_all(scrubbed.as_bytes())?;
            f.sync_all()
        });
        if wrote.is_ok() {
            if fs::rename(&tmp_path, path).is_err() {
                let _ = fs::remove_file(&tmp_path);
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
        }
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
}

fn spawn_bounded_reader<R: Read + Send + 'static>(mut reader: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if kept.len() < WORKER_LOG_CAPTURE_MAX_BYTES {
                        let take = n.min(WORKER_LOG_CAPTURE_MAX_BYTES - kept.len());
                        kept.extend_from_slice(&chunk[..take]);
                    }
                }
                Err(_) => break,
            }
        }
        kept
    })
}

fn worker_log_paths(
    home: &jeo_bot_store::BotHome,
    dispatch_id: &str,
) -> (PathBuf, PathBuf, PathBuf) {
    let dir = home.workers_dir();
    (
        dir.join(format!("{dispatch_id}.out")),
        dir.join(format!("{dispatch_id}.err")),
        dir.join(format!("{dispatch_id}.exit")),
    )
}

fn read_exit_code_sidecar(path: &Path) -> Option<i32> {
    let raw = fs::read_to_string(path).ok()?;
    raw.trim().parse::<i32>().ok()
}

fn finalize_worker_completion(
    home: &jeo_bot_store::BotHome,
    dispatch: &WorkerDispatch,
    exit_code: Option<i32>,
    reason: &str,
    stdout_prev: Option<&str>,
    stderr_prev: Option<&str>,
) -> Result<(WorkerDispatchState, String, bool), BotsError> {
    let succeeded = exit_code == Some(0);
    let next_state = if succeeded {
        WorkerDispatchState::Succeeded
    } else {
        WorkerDispatchState::Failed
    };
    let fin_ts = now_iso();
    let db = home.open_db()?;
    let won = db.finalize_worker_dispatch_if_active(
        &dispatch.id,
        next_state,
        LivenessVerdict::Exited,
        Some(reason),
        exit_code,
        stdout_prev,
        stderr_prev,
        &fin_ts,
    )?;
    if !won {
        // Another poller/reaper/stop already finalized this worker atomically.
        // Do NOT emit duplicate mail, overwrite task status, or double-increment failures.
        if let Ok(Some(cur)) = db.get_worker_dispatch(&dispatch.id) {
            return Ok((cur.state, cur.finished_at.unwrap_or(fin_ts), false));
        }
        return Ok((next_state, fin_ts, false));
    }
    let is_start_failure = matches!(exit_code, Some(126 | 127));
    let mut tripped = false;
    if is_start_failure {
        let prev_failures = db
            .get_orch_task(&dispatch.task_id)?
            .map(|t| t.consecutive_start_failures)
            .unwrap_or(0);
        let next_failures = prev_failures.saturating_add(1);
        tripped = matches!(
            evaluate_start_failure_circuit(next_failures),
            CircuitDecision::Tripped { .. }
        );
        let task_status = if tripped {
            OrchTaskStatus::CircuitBroken
        } else {
            OrchTaskStatus::Failed
        };
        let _ = db.update_orch_task_status_and_failures(
            &dispatch.task_id,
            task_status,
            next_failures,
            stderr_prev.or(stdout_prev).or(Some(reason)),
        );
        if tripped {
            let _ = db.insert_agent_mail(&NewAgentMailInput {
                run_id: Some(dispatch.run_id.clone()),
                task_id: Some(dispatch.task_id.clone()),
                dispatch_id: Some(dispatch.id.clone()),
                item_id: dispatch.item_id,
                thread_id: Some(format!("task:{}", dispatch.task_id)),
                chat_id: None,
                reply_to_id: None,
                from_addr: "system:orchestrator".to_string(),
                to_addr: format!("bot:{}", dispatch.bot_slug),
                resolved_targets: vec![format!("bot:{}", dispatch.bot_slug)],
                kind: AgentMailKind::Escalation,
                priority: MailPriority::High,
                subject: format!(
                    "Circuit breaker tripped for task {} ({next_failures} start failures)",
                    dispatch.task_id
                ),
                body: format!(
                    "Worker {} failed to launch (exit={exit_code:?}, consecutive_failures={next_failures}). Automatic retries halted.",
                    dispatch.id
                ),
                payload_json: None,
            });
        }
    } else {
        let _ = db.update_orch_task_status_and_failures(
            &dispatch.task_id,
            if succeeded {
                OrchTaskStatus::Completed
            } else {
                OrchTaskStatus::Failed
            },
            0,
            stdout_prev.or(stderr_prev).or(Some(reason)),
        );
    }

    let subject = if succeeded {
        format!("Worker {} succeeded", dispatch.id)
    } else if exit_code.is_none() {
        format!("Worker {} exited with unknown status", dispatch.id)
    } else {
        format!(
            "Worker {} failed (exit {})",
            dispatch.id,
            exit_code.unwrap_or(-1)
        )
    };
    let body = stdout_prev
        .map(str::to_string)
        .or_else(|| stderr_prev.map(str::to_string))
        .unwrap_or_else(|| format!("exit_code={exit_code:?} ({reason})"));
    let _ = db.insert_agent_mail(&NewAgentMailInput {
        run_id: Some(dispatch.run_id.clone()),
        task_id: Some(dispatch.task_id.clone()),
        dispatch_id: Some(dispatch.id.clone()),
        item_id: dispatch.item_id,
        thread_id: Some(format!("dispatch:{}", dispatch.id)),
        chat_id: None,
        reply_to_id: None,
        from_addr: format!("worker:{}", dispatch.id),
        to_addr: format!("bot:{}", dispatch.bot_slug),
        resolved_targets: vec![format!("bot:{}", dispatch.bot_slug)],
        kind: if succeeded {
            AgentMailKind::WorkerDone
        } else {
            AgentMailKind::Escalation
        },
        priority: if succeeded {
            MailPriority::Normal
        } else {
            MailPriority::High
        },
        subject,
        body,
        payload_json: None,
    });
    Ok((next_state, fin_ts, tripped))
}

impl BotOrchestrator {
    pub fn orch_run_create(
        &self,
        objective: &str,
        bot_slug: Option<&str>,
        coordinator_id: Option<&str>,
    ) -> Result<OrchRun, BotsError> {
        let obj = objective.trim();
        if obj.is_empty() {
            return Err(BotsError::InvalidArg(
                "run objective must not be empty".into(),
            ));
        }
        let ts = now_iso();
        let id = format!("run_{}", &random_hex(6)?);
        let run = OrchRun {
            id,
            objective: obj.to_string(),
            bot_slug: bot_slug.map(str::to_string),
            parent_bot_slug: bot_slug.map(str::to_string),
            coordinator_id: coordinator_id.map(str::to_string),
            status: OrchRunStatus::Active,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_orch_run(&run)?;
        Ok(run)
    }

    pub fn orch_run_list(&self, limit: usize) -> Result<Vec<OrchRun>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_orch_runs(limit)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn orch_task_create(
        &self,
        run_id: &str,
        title: &str,
        prompt: &str,
        deps: &[String],
        delegation_depth: u32,
        item_id: Option<u64>,
        worktree_id: Option<&str>,
    ) -> Result<OrchTask, BotsError> {
        validate_delegation_depth(delegation_depth)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let ts = now_iso();
        let id = format!("task_{}", &random_hex(6)?);
        let task = OrchTask {
            id,
            run_id: run_id.to_string(),
            title: title.trim().to_string(),
            prompt: prompt.to_string(),
            deps: deps.to_vec(),
            status: if deps.is_empty() {
                OrchTaskStatus::Ready
            } else {
                OrchTaskStatus::Pending
            },
            delegation_depth,
            consecutive_start_failures: 0,
            item_id,
            worktree_id: worktree_id.map(str::to_string),
            parent_bot_slug: None,
            result_summary: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_orch_task(&task)?;
        Ok(task)
    }

    pub fn orch_task_list(&self, run_id: Option<&str>) -> Result<Vec<OrchTask>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_orch_tasks(run_id)?)
    }

    fn check_worker_start_guards(
        &self,
        req: &WorkerStartRequest,
    ) -> Result<(Option<String>, u32, Option<String>), BotsError> {
        let effective_parent_id = req.parent_dispatch_id.clone().or_else(|| {
            std::env::var("JEO_BOT_DISPATCH_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
        if let Some(ref tid) = req.task_id {
            let active_for_task = {
                let db = self.home.open_db()?;
                db.list_active_workers_for_task(tid)?
            };
            let mut still_active = Vec::new();
            for existing_w in active_for_task {
                match self.orch_worker_status(&existing_w.id) {
                    Ok(refreshed) if refreshed.state.is_active() => {
                        still_active.push(refreshed.id);
                    }
                    Ok(_) => {}
                    Err(_) => still_active.push(existing_w.id),
                }
            }
            if !still_active.is_empty() && !req.force_supersede {
                return Err(BotsError::Conflict(format!(
                    "task '{tid}' already has active worker(s): {}; stop them or pass --force to supersede",
                    still_active.join(", ")
                )));
            }
        }
        let db = self.home.open_db()?;
        let mut inherited_run_id: Option<String> = None;
        let delegation_depth = if let Some(ref parent_id) = effective_parent_id {
            let parent = db.get_worker_dispatch(parent_id)?.ok_or_else(|| {
                BotsError::InvalidArg(format!("parent dispatch '{parent_id}' not found"))
            })?;
            inherited_run_id = Some(parent.run_id);
            parent.delegation_depth.saturating_add(1)
        } else {
            0
        };
        if let Err(e) = validate_delegation_depth(delegation_depth) {
            return Err(BotsError::InvalidArg(e.to_string()));
        }
        if let Some(ref tid) = req.task_id {
            let existing = db
                .get_orch_task(tid)?
                .ok_or_else(|| BotsError::InvalidArg(format!("orch task '{tid}' not found")))?;
            if existing.status == OrchTaskStatus::CircuitBroken
                || matches!(
                    evaluate_start_failure_circuit(existing.consecutive_start_failures),
                    CircuitDecision::Tripped { .. }
                )
            {
                return Err(BotsError::InvalidArg(format!(
                    "circuit breaker tripped for task '{}' after {} consecutive start failures (max {MAX_CONSECUTIVE_START_FAILURES})",
                    existing.id, existing.consecutive_start_failures
                )));
            }
        }
        Ok((effective_parent_id, delegation_depth, inherited_run_id))
    }

    pub fn orch_worker_start(&self, req: &WorkerStartRequest) -> Result<WorkerDispatch, BotsError> {
        self.orch_worker_start_with_reaper(req, false, None)
    }

    pub fn orch_worker_start_with_reaper(
        &self,
        req: &WorkerStartRequest,
        spawn_reaper: bool,
        on_finish: Option<Box<dyn FnOnce() + Send>>,
    ) -> Result<WorkerDispatch, BotsError> {
        // H-3: Reject uppercase/invalid bot slugs so APFS case-folding cannot bypass `bot:<slug>` taint.
        jeo_bot_policy::validate_bot_slug(&req.bot_slug)
            .map_err(|e| BotsError::InvalidArg(format!("invalid bot slug: {e}")))?;
        let canonical_bot = req.bot_slug.as_str();
        // Wave 3: execute directly inside an existing persistent provider session when --session is set.
        if let Some(ref sid) = req.session_id {
            let prompt_text = req
                .prompt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&req.command);
            // M12: Enforce identical delegation depth, circuit breaker, and duplicate active worker guards.
            let (effective_parent_id, delegation_depth, inherited_run_id) =
                self.check_worker_start_guards(req)?;
            let db = self.home.open_db()?;
            let sess = db
                .get_provider_session(sid)?
                .ok_or_else(|| BotsError::InvalidArg(format!("session '{sid}' not found")))?;
            if sess.state == jeo_bot_types::ProviderSessionState::Stopped {
                return Err(BotsError::InvalidArg(format!(
                    "session '{sid}' is stopped; resume it before starting a worker"
                )));
            }
            if let Some(ref rid) = req.run_id {
                if db.get_orch_run(rid)?.is_none() {
                    return Err(BotsError::InvalidArg(format!("orch run '{rid}' not found")));
                }
            }
            drop(db);

            // R2-H3 + R3-L1: Enforce on_worker_event hook BEFORE inserting orch_runs, orch_tasks,
            // or worker_dispatches rows so a plugin deny leaves zero orphan rows in SQLite.
            let dispatch_id = format!("wrk_{}", &random_hex(6)?);
            let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
            let hk = phost
                .dispatch_hook(
                    jeo_bot_types::PluginHookEvent::OnWorkerEvent,
                    serde_json::json!({ "action": "start", "dispatch_id": dispatch_id, "session_id": sid, "bot": sess.bot_slug }),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            if !hk.allowed {
                let reason = hk
                    .outcomes
                    .iter()
                    .find_map(|o| o.reason.clone())
                    .unwrap_or_else(|| "denied by plugin on_worker_event hook".to_string());
                return Err(BotsError::InvalidArg(format!(
                    "worker start blocked: {reason}"
                )));
            }

            let db = self.home.open_db()?;
            let run_id = if let Some(ref rid) = req.run_id {
                rid.clone()
            } else if let Some(rid) = inherited_run_id {
                rid
            } else {
                let ts = now_iso();
                let rid = format!("run_{}", &random_hex(6)?);
                db.insert_orch_run(&OrchRun {
                    id: rid.clone(),
                    objective: prompt_text.chars().take(80).collect(),
                    bot_slug: Some(sess.bot_slug.clone()),
                    parent_bot_slug: Some(sess.bot_slug.clone()),
                    coordinator_id: Some(format!("session:{sid}")),
                    status: OrchRunStatus::Active,
                    created_at: ts.clone(),
                    updated_at: ts,
                })?;
                rid
            };
            let task_id = if let Some(ref tid) = req.task_id {
                tid.clone()
            } else {
                let ts = now_iso();
                let tid = format!("task_{}", &random_hex(6)?);
                db.insert_orch_task(&OrchTask {
                    id: tid.clone(),
                    run_id: run_id.clone(),
                    title: prompt_text.chars().take(80).collect(),
                    prompt: prompt_text.to_string(),
                    deps: Vec::new(),
                    status: OrchTaskStatus::Dispatched,
                    delegation_depth,
                    consecutive_start_failures: 0,
                    item_id: req.item_id,
                    worktree_id: req.worktree_id.clone(),
                    parent_bot_slug: Some(sess.bot_slug.clone()),
                    result_summary: None,
                    created_at: ts.clone(),
                    updated_at: ts,
                })?;
                tid
            };
            let ts = now_iso();
            let mut dispatch = WorkerDispatch {
                id: dispatch_id.clone(),
                run_id: run_id.clone(),
                task_id: task_id.clone(),
                parent_dispatch_id: effective_parent_id,
                delegation_depth,
                bot_slug: sess.bot_slug.clone(),
                agent: Some(sess.provider.clone()),
                command: format!("session:{sid}"),
                worktree_id: req.worktree_id.clone(),
                worktree_path: sess.worktree_path.clone(),
                item_id: req.item_id,
                pid: None,
                pgid: None,
                proc_start_time: None,
                state: WorkerDispatchState::Running,
                liveness: LivenessVerdict::Live,
                liveness_reason: Some(format!("session:{sid}")),
                exit_code: None,
                stdout_preview: None,
                stderr_preview: None,
                started_at: ts.clone(),
                updated_at: ts,
                finished_at: None,
            };
            db.insert_worker_dispatch(&dispatch)?;
            drop(db);

            match self.session_send(&crate::sessions::SessionSendRequest {
                session_id: sid.clone(),
                prompt: prompt_text.to_string(),
                pinned: false,
                dispatch_id: Some(dispatch_id.clone()),
                confirm_owner: req.confirm_owner,
                dry_run: req.dry_run,
            }) {
                Ok(res) => {
                    let prev: String = res
                        .reply_text
                        .chars()
                        .take(WORKER_PREVIEW_MAX_BYTES)
                        .collect();
                    let (st, fin_ts, _) = finalize_worker_completion(
                        &self.home,
                        &dispatch,
                        Some(0),
                        "session_turn_completed",
                        Some(&prev),
                        None,
                    )?;
                    dispatch.state = st;
                    dispatch.liveness = LivenessVerdict::Exited;
                    dispatch.liveness_reason = Some("session_turn_completed".to_string());
                    dispatch.exit_code = Some(0);
                    dispatch.stdout_preview = Some(prev);
                    dispatch.finished_at = Some(fin_ts);
                    let _ = phost.dispatch_hook(
                        jeo_bot_types::PluginHookEvent::OnWorkerEvent,
                        serde_json::json!({ "action": "finish", "dispatch_id": dispatch.id, "state": dispatch.state.as_str() }),
                    );
                    if let Some(cb) = on_finish {
                        cb();
                    }
                    return Ok(dispatch);
                }
                Err(err) => {
                    let emsg = redact_secrets_and_pii(&err.to_string()).text;
                    let _ = finalize_worker_completion(
                        &self.home,
                        &dispatch,
                        Some(1),
                        "session_turn_failed",
                        None,
                        Some(&emsg),
                    );
                    let _ = phost.dispatch_hook(
                        jeo_bot_types::PluginHookEvent::OnWorkerEvent,
                        serde_json::json!({ "action": "failed", "dispatch_id": dispatch.id, "error": emsg }),
                    );
                    if let Some(cb) = on_finish {
                        cb();
                    }
                    return Err(err);
                }
            }
        }
        if req.command.trim().is_empty() {
            return Err(BotsError::InvalidArg(
                "worker command must not be empty".into(),
            ));
        }
        let wt_path = Path::new(&req.worktree_path);
        // H-1 + M-1: Shared validator rejects symlinked leaf OR parent components (incl. trailing `/`
        // and `/.` and logical `$PWD` for `.`), then compares against stored canonical paths WITHOUT
        // re-canonicalizing stored references.
        let canon_wt_buf = jeo_bot_policy::validate_non_symlink_workspace_dir(wt_path)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !canon_wt_buf.is_dir() {
            return Err(BotsError::InvalidArg(format!(
                "worktree path '{}' does not exist or is not a directory",
                req.worktree_path
            )));
        }
        let canon_wt_path = canon_wt_buf.to_string_lossy().to_string();
        if let Some(ref wid) = req.worktree_id {
            let db_chk = self.home.open_db()?;
            if let Some(managed) = db_chk.get_managed_worktree(wid)? {
                let exp_canon = jeo_bot_policy::verify_stored_canonical_workspace(
                    &managed.worktree_path,
                    &format!("managed worktree '{wid}'"),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
                .to_string_lossy()
                .to_string();
                if exp_canon != canon_wt_path {
                    return Err(BotsError::InvalidArg(format!(
                        "managed worktree '{wid}' canonical path drifted ('{canon_wt_path}' != '{exp_canon}')"
                    )));
                }
            }
        }
        if let Some(ref sp_slug) = req.space_slug {
            let db_chk = self.home.open_db()?;
            if let Some(sp) = db_chk.get_space(&sp_slug.trim().to_ascii_lowercase())? {
                // M-1: ALWAYS verify the space's stored canonical workspace path (catches parent
                // symlink swap even when `req.worktree_path` differs or matches via another spelling!).
                let sp_hint = format!(
                    "jeo-bot space update {} --workspace <absolute-non-symlink-dir>",
                    sp.slug
                );
                let sp_expected = jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
                    &sp.workspace_path,
                    &format!("space '{}' workspace", sp.slug),
                    Some(&sp_hint),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
                .to_string_lossy()
                .to_string();
                let req_norm = jeo_bot_policy::lexical_clean_abs_path(wt_path)
                    .map(|p| jeo_bot_policy::normalize_stored_canonical_path(&p.to_string_lossy()))
                    .unwrap_or_else(|_| wt_path.to_path_buf());
                let sp_norm = jeo_bot_policy::normalize_stored_canonical_path(&sp.workspace_path);
                if req_norm == sp_norm && sp_expected != canon_wt_path {
                    return Err(BotsError::InvalidArg(format!(
                        "space '{}' workspace canonical path drifted ('{canon_wt_path}' != '{sp_expected}')",
                        sp.slug
                    )));
                }
            }
        }
        if let Ok(bot_cfg) = self.home.load_bot(canonical_bot) {
            let req_norm = jeo_bot_policy::lexical_clean_abs_path(wt_path)
                .map(|p| jeo_bot_policy::normalize_stored_canonical_path(&p.to_string_lossy()))
                .unwrap_or_else(|_| wt_path.to_path_buf());
            let bot_norm = jeo_bot_policy::normalize_stored_canonical_path(&bot_cfg.workspace);
            if req_norm == bot_norm {
                let bot_hint = format!(
                    "jeo-bot edit {} --workspace <absolute-non-symlink-dir>",
                    bot_cfg.slug
                );
                let _ = jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
                    &bot_cfg.workspace,
                    &format!("bot '{}' workspace", bot_cfg.slug),
                    Some(&bot_hint),
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            }
        }

        // M7: Refuse workspaces equal to or containing `$JEO_BOT_HOME`.
        jeo_bot_policy::validate_workspace_not_containing_home(
            Path::new(&canon_wt_path),
            &self.home.root,
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        // H1 + H-3 + L-5: Gate tainted side-effectful worker spawns via Sentinel Approval BEFORE creating rows.
        // Include canonical worktree/cwd in the resource digest so approval for worktree A cannot run in B.
        let eff_session_id = req.session_id.clone().or_else(|| {
            std::env::var("JEO_BOT_SESSION_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
        let worker_gate_resource = format!("cwd={canon_wt_path}\ncmd={}", req.command);
        match self.gate_tainted_operation(
            eff_session_id.as_deref(),
            req.space_slug.as_deref(),
            Some(canonical_bot),
            "worker_start",
            "worker_start",
            &worker_gate_resource,
            false,
        )? {
            crate::TaintedGateOutcome::Allow { .. } => {}
            crate::TaintedGateOutcome::ApprovalRequired {
                approval_id,
                reason,
                ..
            } => {
                return Err(BotsError::InvalidArg(format!(
                    "sentinel_approval_required:{approval_id}: {reason}"
                )));
            }
        }

        // M2: default `--parent` to propagated `JEO_BOT_DISPATCH_ID` when omitted so nested
        // spawns enforce MAX_DELEGATION_DEPTH = 4 automatically.
        let effective_parent_id = req.parent_dispatch_id.clone().or_else(|| {
            std::env::var("JEO_BOT_DISPATCH_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });

        // L9: refresh any active workers on the target task before checking exclusivity.
        if let Some(ref tid) = req.task_id {
            let active_for_task = {
                let db = self.home.open_db()?;
                db.list_active_workers_for_task(tid)?
            };
            let mut still_active = Vec::new();
            for existing_w in active_for_task {
                match self.orch_worker_status(&existing_w.id) {
                    Ok(refreshed) if refreshed.state.is_active() => {
                        still_active.push(refreshed.id);
                    }
                    Ok(_) => {}
                    Err(_) => still_active.push(existing_w.id),
                }
            }
            if !still_active.is_empty() && !req.force_supersede {
                return Err(BotsError::Conflict(format!(
                    "task '{tid}' already has active worker(s): {}; stop them or pass --force to supersede",
                    still_active.join(", ")
                )));
            }
        }

        let db = self.home.open_db()?;

        // Enforce MAX_DELEGATION_DEPTH = 4 using effective parent dispatch depth.
        let mut inherited_run_id: Option<String> = None;
        let delegation_depth = if let Some(ref parent_id) = effective_parent_id {
            let parent = db.get_worker_dispatch(parent_id)?.ok_or_else(|| {
                BotsError::InvalidArg(format!("parent dispatch '{parent_id}' not found"))
            })?;
            inherited_run_id = Some(parent.run_id);
            parent.delegation_depth.saturating_add(1)
        } else {
            0
        };
        if let Err(e) = validate_delegation_depth(delegation_depth) {
            return Err(BotsError::InvalidArg(e.to_string()));
        }

        // P3: resolve existing task BEFORE creating any OrchRun so `--task <id>` without
        // `--run`/`--parent` inherits the task's own `run_id` and avoids orphan empty runs.
        let mut existing_task = if let Some(ref tid) = req.task_id {
            let existing = db
                .get_orch_task(tid)?
                .ok_or_else(|| BotsError::InvalidArg(format!("orch task '{tid}' not found")))?;
            if existing.status == OrchTaskStatus::CircuitBroken
                || matches!(
                    evaluate_start_failure_circuit(existing.consecutive_start_failures),
                    CircuitDecision::Tripped { .. }
                )
            {
                return Err(BotsError::InvalidArg(format!(
                    "circuit breaker tripped for task '{}' after {} consecutive start failures (max {MAX_CONSECUTIVE_START_FAILURES})",
                    existing.id, existing.consecutive_start_failures
                )));
            }
            Some(existing)
        } else {
            None
        };

        // Validate explicit --run BEFORE dispatching hook or inserting any rows.
        if let Some(ref rid) = req.run_id {
            if db.get_orch_run(rid)?.is_none() {
                return Err(BotsError::InvalidArg(format!("orch run '{rid}' not found")));
            }
        }
        drop(db);

        let dispatch_id = format!("wrk_{}", &random_hex(6)?);
        // R2-H3 + R3-L1: Enforce on_worker_event hook BEFORE inserting orch_runs, orch_tasks,
        // reserving worker_dispatches, or spawning /bin/sh -c (zero orphan DB rows on deny).
        let phost_w = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk_w = phost_w
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnWorkerEvent,
                serde_json::json!({
                    "action": "start",
                    "dispatch_id": dispatch_id,
                    "task_id": existing_task.as_ref().map(|t| t.id.as_str()),
                    "bot": req.bot_slug,
                }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk_w.allowed {
            let reason = hk_w
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_worker_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "worker start blocked: {reason}"
            )));
        }

        let db = self.home.open_db()?;
        // Ensure run exists (explicit --run > parent dispatch > existing task > new run).
        let run_id = if let Some(ref rid) = req.run_id {
            rid.clone()
        } else if let Some(rid) = inherited_run_id {
            rid
        } else if let Some(ref existing) = existing_task {
            existing.run_id.clone()
        } else {
            let ts = now_iso();
            let rid = format!("run_{}", &random_hex(6)?);
            db.insert_orch_run(&OrchRun {
                id: rid.clone(),
                objective: req
                    .prompt
                    .clone()
                    .unwrap_or_else(|| req.command.chars().take(80).collect()),
                bot_slug: Some(req.bot_slug.clone()),
                parent_bot_slug: Some(req.bot_slug.clone()),
                coordinator_id: Some(format!("bot:{}", req.bot_slug)),
                status: OrchRunStatus::Active,
                created_at: ts.clone(),
                updated_at: ts,
            })?;
            rid
        };

        // Create task automatically when `--task` was not supplied.
        let mut task = if let Some(existing) = existing_task.take() {
            existing
        } else {
            let ts = now_iso();
            let tid = format!("task_{}", &random_hex(6)?);
            let created = OrchTask {
                id: tid,
                run_id: run_id.clone(),
                title: req
                    .prompt
                    .clone()
                    .unwrap_or_else(|| req.command.clone())
                    .chars()
                    .take(80)
                    .collect(),
                prompt: req.prompt.clone().unwrap_or_else(|| req.command.clone()),
                deps: Vec::new(),
                status: OrchTaskStatus::Ready,
                delegation_depth,
                consecutive_start_failures: 0,
                item_id: req.item_id,
                worktree_id: req.worktree_id.clone(),
                parent_bot_slug: Some(req.bot_slug.clone()),
                result_summary: None,
                created_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_orch_task(&created)?;
            created
        };

        let workers_dir = self.home.workers_dir();
        ensure_private_dir(&workers_dir)?;
        let (out_path, err_path, exit_path) = worker_log_paths(&self.home, &dispatch_id);
        let _ = fs::remove_file(&exit_path);

        // N5: atomically reserve the worker row inside BEGIN IMMEDIATE BEFORE spawning so
        // concurrent starts on the same task allow strictly 1 active worker (unless forced).
        let reserve_ts = now_iso();
        let mut dispatch = WorkerDispatch {
            id: dispatch_id.clone(),
            run_id: run_id.clone(),
            task_id: task.id.clone(),
            parent_dispatch_id: effective_parent_id.clone(),
            delegation_depth,
            bot_slug: req.bot_slug.clone(),
            agent: req.agent.clone(),
            command: redact_secrets_and_pii(&req.command).text,
            worktree_id: req.worktree_id.clone(),
            worktree_path: canon_wt_path.clone(),
            item_id: req.item_id,
            pid: None,
            pgid: None,
            proc_start_time: None,
            state: WorkerDispatchState::Starting,
            liveness: LivenessVerdict::Unverifiable,
            liveness_reason: Some("starting".to_string()),
            exit_code: None,
            stdout_preview: None,
            stderr_preview: None,
            started_at: reserve_ts.clone(),
            updated_at: reserve_ts,
            finished_at: None,
        };
        if let Err(active_ids) =
            db.insert_worker_dispatch_exclusive(&dispatch, req.force_supersede)?
        {
            return Err(BotsError::Conflict(format!(
                "task '{}' already has active worker(s): {}; stop them or pass --force to supersede",
                task.id,
                active_ids.join(", ")
            )));
        }

        // Prepare scrubbed child env propagating BOTH JEO_BOT_RUN_ID and JEO_BOT_DISPATCH_ID (M2).
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let mut extra = BTreeMap::new();
        extra.insert("JEO_BOT_RUN_ID".to_string(), Some(run_id.clone()));
        extra.insert("JEO_BOT_DISPATCH_ID".to_string(), Some(dispatch_id.clone()));
        let child_env = build_bot_child_env(&base_env, &extra);

        // H3 + H4 + M6 + M7 + M8 + L7: Resolve sandbox config strictly (env typo fails closed;
        // unset env falls back to Space.sandbox_mode) and prepare BOTH `--wait` AND detached
        // workers through the single shared `prepare_sandboxed_command` helper (inline Seatbelt `-p`,
        // unique per-run 0700 temp dir, TMPDIR, linked-worktree git writes).
        let space_sb_mode = self.resolve_space_sandbox_mode_for_workspace(
            &[canon_wt_buf.as_path()],
            Some(canonical_bot),
            req.space_slug.as_deref(),
        )?;
        let (sandbox_mode, sandbox_egress) =
            jeo_bot_store::resolve_effective_sandbox_config(space_sb_mode)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        // N1: daemon workers (`spawn_reaper == true`) MUST use the exact same 0600 file logs
        // and `.exit` sidecar wrapper as detached CLI workers so SIGTERM to the daemon never
        // causes SIGPIPE or loses the exit code. Only synchronous `--wait` captures pipes.
        let capture_pipes = req.wait;
        let mut sb_wait_temp_guard: Option<jeo_bot_store::SandboxTempDirGuard> = None;
        let spawn_result: Result<std::process::Child, String> = if req.force_spawn_fail_for_test {
            Err("forced_spawn_failure_for_test".to_string())
        } else if capture_pipes {
            let prepared = jeo_bot_store::prepare_sandboxed_command(
                sandbox_mode,
                sandbox_egress,
                Path::new(&canon_wt_path),
                &self.home.root,
                &[],
                &[],
                "/bin/sh",
                &["-c".to_string(), req.command.clone()],
                &child_env,
            )
            .map_err(|e| e.to_string());
            match prepared {
                Err(e) => Err(e),
                Ok(prep) => {
                    let mut cmd = Command::new(&prep.program);
                    cmd.args(&prep.args)
                        .current_dir(&prep.workspace)
                        .env_clear()
                        .envs(&prep.env)
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped());
                    #[cfg(unix)]
                    {
                        use std::os::unix::process::CommandExt;
                        cmd.process_group(0);
                    }
                    #[cfg(feature = "test-loopback")]
                    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    sb_wait_temp_guard = Some(prep.temp_dir_guard);
                    cmd.spawn().map_err(|e| format!("spawn failed: {e}"))
                }
            }
        } else {
            // H3 + H4 + L5 + L7 + N1 + N7: prepare detached worker under the exact same OS
            // sandbox (`sandbox-exec -p` / `bwrap`) and pass program + args via positional `"$@"`
            // so arbitrary inline SBPL profiles are never shell-interpolated. The outer wrapper
            // applies `umask 077` strictly when writing `.exit`, then deletes `sb_tmp`.
            let files = (|| -> std::io::Result<(fs::File, fs::File)> {
                Ok((
                    open_private_log_file(&out_path)?,
                    open_private_log_file(&err_path)?,
                ))
            })();
            match files {
                Err(e) => Err(format!("log open failed: {e}")),
                Ok((out_file, err_file)) => {
                    let prepared = jeo_bot_store::prepare_sandboxed_command(
                        sandbox_mode,
                        sandbox_egress,
                        Path::new(&canon_wt_path),
                        &self.home.root,
                        &[],
                        &[out_path.clone(), err_path.clone()],
                        "/bin/sh",
                        &["-c".to_string(), req.command.clone()],
                        &child_env,
                    )
                    .map_err(|e| e.to_string());
                    match prepared {
                        Err(e) => Err(e),
                        Ok(prep) => {
                            let exit_path_s = exit_path.to_string_lossy().to_string();
                            let sb_tmp_s = prep
                                .temp_dir_guard
                                .into_path_for_detached()
                                .map(|p| p.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let mut cmd = Command::new("/bin/sh");
                            cmd.args([
                                "-c",
                                "_jb_u=$(umask); exit_f=\"$1\"; sb_tmp=\"$2\"; shift 2; \"$@\"; ec=$?; umask 077; tmp=\"$exit_f.tmp\"; printf '%d\\n' \"$ec\" > \"$tmp\" && mv -f \"$tmp\" \"$exit_f\"; umask \"$_jb_u\"; if [ -n \"$sb_tmp\" ]; then rm -rf \"$sb_tmp\"; fi; exit \"$ec\"",
                                "jeo-worker-wrap",
                                &exit_path_s,
                                &sb_tmp_s,
                                &prep.program,
                            ])
                            .args(&prep.args)
                            .current_dir(&prep.workspace)
                            .env_clear()
                            .envs(&prep.env)
                            .stdin(Stdio::null())
                            .stdout(Stdio::from(out_file))
                            .stderr(Stdio::from(err_file));
                            #[cfg(unix)]
                            {
                                use std::os::unix::process::CommandExt;
                                cmd.process_group(0);
                            }
                            #[cfg(feature = "test-loopback")]
                            let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                                .write()
                                .unwrap_or_else(|e| e.into_inner());
                            let spawned = cmd.spawn().map_err(|e| format!("spawn failed: {e}"));
                            if spawned.is_err() && !sb_tmp_s.is_empty() {
                                let _ = fs::remove_dir_all(&sb_tmp_s);
                            }
                            spawned
                        }
                    }
                }
            }
        };

        let mut child = match spawn_result {
            Ok(c) => c,
            Err(spawn_err) => {
                let next_failures = task.consecutive_start_failures.saturating_add(1);
                let ts = now_iso();
                let tripped = matches!(
                    evaluate_start_failure_circuit(next_failures),
                    CircuitDecision::Tripped { .. }
                );
                let next_task_status = if tripped {
                    OrchTaskStatus::CircuitBroken
                } else {
                    OrchTaskStatus::Failed
                };
                task.consecutive_start_failures = next_failures;
                db.update_orch_task_status_and_failures(
                    &task.id,
                    next_task_status,
                    next_failures,
                    Some(&spawn_err),
                )?;
                let scrubbed_err = redact_secrets_and_pii(&spawn_err).text;
                db.update_worker_dispatch_runtime(
                    &dispatch_id,
                    WorkerDispatchState::Failed,
                    LivenessVerdict::Exited,
                    Some(&format!("spawn_failed:{spawn_err}")),
                    None,
                    None,
                    Some(&scrubbed_err),
                    Some(&ts),
                )?;

                if tripped {
                    let _ = db.insert_agent_mail(&NewAgentMailInput {
                        run_id: Some(run_id),
                        task_id: Some(task.id.clone()),
                        dispatch_id: Some(dispatch_id),
                        item_id: req.item_id,
                        thread_id: Some(format!("task:{}", task.id)),
                        chat_id: None,
                        reply_to_id: None,
                        from_addr: "system:orchestrator".to_string(),
                        to_addr: format!("bot:{}", req.bot_slug),
                        resolved_targets: vec![format!("bot:{}", req.bot_slug)],
                        kind: AgentMailKind::Escalation,
                        priority: MailPriority::High,
                        subject: format!(
                            "Circuit breaker tripped for task {} ({next_failures} start failures)",
                            task.id
                        ),
                        body: format!(
                            "Worker start failed {next_failures} consecutive times (max {MAX_CONSECUTIVE_START_FAILURES}). Last error: {spawn_err}. Automatic retries halted."
                        ),
                        payload_json: None,
                    });
                }
                return Err(BotsError::InvalidArg(format!(
                    "worker start failed (failures={next_failures}, circuit_broken={tripped}): {spawn_err}"
                )));
            }
        };

        let pid = child.id();
        let proc_start_time = read_process_start_time(pid);
        if let Err(db_err) =
            db.update_worker_dispatch_started(&dispatch_id, pid, pid, proc_start_time.as_deref())
        {
            // P1: if post-spawn DB update fails, terminate the spawned process group and
            // atomically mark the reserved row Failed so it never lingers as `starting`.
            let _ = signal_process_group_esrch(pid, "TERM");
            for _ in 0..5 {
                if probe_pgid_liveness(pid).0 == LivenessVerdict::Exited {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if probe_pgid_liveness(pid).0 != LivenessVerdict::Exited {
                let _ = signal_process_group_esrch(pid, "KILL");
            }
            let _ = child.wait();
            let ts = now_iso();
            let scrubbed_err = redact_secrets_and_pii(&db_err.to_string()).text;
            let _ = db.finalize_worker_dispatch_if_active(
                &dispatch_id,
                WorkerDispatchState::Failed,
                LivenessVerdict::Exited,
                Some("start_db_update_failed"),
                None,
                None,
                Some(&scrubbed_err),
                &ts,
            );
            return Err(db_err.into());
        }
        dispatch.pid = Some(pid);
        dispatch.pgid = Some(pid);
        dispatch.proc_start_time = proc_start_time;
        dispatch.state = WorkerDispatchState::Running;
        dispatch.liveness = LivenessVerdict::Live;
        dispatch.liveness_reason = Some("process_alive".to_string());
        db.update_orch_task_status_and_failures(
            &task.id,
            OrchTaskStatus::Dispatched,
            task.consecutive_start_failures,
            None,
        )?;

        // Auto-link to Item and move Item to Working unless NeedsYou with open questions.
        if let Some(item_id) = req.item_id {
            let _ = db.add_item_link(
                item_id,
                "dispatch",
                &dispatch.id,
                Some(&format!(
                    "worker {} (depth {delegation_depth})",
                    dispatch.id
                )),
                "open",
                &format!("bot:{}", req.bot_slug),
            );
            if let Ok(Some(item)) = db.get_item(item_id) {
                let open_qs = db.count_item_open_questions(item_id).unwrap_or(0);
                let should_move_working =
                    matches!(item.status, ItemState::Planned | ItemState::Waiting)
                        || (item.status == ItemState::NeedsYou && open_qs == 0);
                if should_move_working {
                    let _ = db.update_item_atomic(
                        item_id,
                        None,
                        Some(ItemState::Working),
                        None,
                        None,
                        None,
                        Some(&format!("Worker {} started", dispatch.id)),
                        &format!("worker:{}", dispatch.id),
                        None,
                    );
                }
            }
        }
        drop(db);

        if req.wait {
            let out_h = child.stdout.take().map(spawn_bounded_reader);
            let err_h = child.stderr.take().map(spawn_bounded_reader);
            let status = child.wait()?;
            drop(sb_wait_temp_guard);
            let code = status.code();
            let out_bytes = out_h.and_then(|h| h.join().ok()).unwrap_or_default();
            let err_bytes = err_h.and_then(|h| h.join().ok()).unwrap_or_default();
            let stdout_prev = write_private_redacted_log(&out_path, &out_bytes);
            let stderr_prev = write_private_redacted_log(&err_path, &err_bytes);
            let reason = if code.is_some() {
                "process_exited"
            } else {
                "process_exited_unknown_status"
            };
            let (next_state, fin_ts, _) = finalize_worker_completion(
                &self.home,
                &dispatch,
                code,
                reason,
                stdout_prev.as_deref(),
                stderr_prev.as_deref(),
            )?;
            dispatch.state = next_state;
            dispatch.liveness = LivenessVerdict::Exited;
            dispatch.liveness_reason = Some(reason.to_string());
            dispatch.exit_code = code;
            dispatch.stdout_preview = stdout_prev;
            dispatch.stderr_preview = stderr_prev;
            dispatch.finished_at = Some(fin_ts);
        } else if spawn_reaper {
            // H4 + N1: daemon reaper thread owns `Child`, calls `wait()` (preventing `<defunct>`
            // zombies), and finalizes from the `.exit` sidecar + 0600 file logs (never pipes!).
            let home_c = self.home.clone();
            let dispatch_c = dispatch.clone();
            let _ = thread::Builder::new()
                .name(format!("jeo-reaper-{}", dispatch.id))
                .spawn(move || {
                    let wait_code = child.wait().ok().and_then(|s| s.code());
                    // Wait for descendants in the same PGID to finish if any remain.
                    if let Some(pgid) = dispatch_c.pgid {
                        loop {
                            let still_stopped = home_c
                                .open_db()
                                .ok()
                                .and_then(|d| d.get_worker_dispatch(&dispatch_c.id).ok().flatten())
                                .is_some_and(|cur| !cur.state.is_active());
                            if still_stopped {
                                break;
                            }
                            let (pv, _) = probe_pgid_liveness(pgid);
                            if pv != LivenessVerdict::Live {
                                break;
                            }
                            thread::sleep(Duration::from_millis(200));
                        }
                    }
                    let already_terminal = home_c
                        .open_db()
                        .ok()
                        .and_then(|d| d.get_worker_dispatch(&dispatch_c.id).ok().flatten())
                        .is_some_and(|cur| !cur.state.is_active());
                    if !already_terminal {
                        let code = read_exit_code_sidecar(&exit_path).or(wait_code);
                        scrub_log_file_in_place(&out_path);
                        scrub_log_file_in_place(&err_path);
                        let stdout_prev = read_preview_file(&out_path);
                        let stderr_prev = read_preview_file(&err_path);
                        let reason = if code.is_some() {
                            "process_exited"
                        } else {
                            "process_exited_unknown_status"
                        };
                        let _ = finalize_worker_completion(
                            &home_c,
                            &dispatch_c,
                            code,
                            reason,
                            stdout_prev.as_deref(),
                            stderr_prev.as_deref(),
                        );
                    }
                    if let Some(cb) = on_finish {
                        cb();
                    }
                });
        } else {
            // M3: catch immediate exit 126/127 startup failures on detached CLI spawns so the
            // 3-failure circuit breaker trips cleanly for nonexistent or non-executable binaries.
            let mut reaped = false;
            for _ in 0..20 {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        reaped = true;
                        // H7: if surviving descendants remain in the PGID, keep the worker Live.
                        if probe_pgid_liveness(pid).0 == LivenessVerdict::Live {
                            dispatch.liveness_reason = Some("pgid_descendants_alive".to_string());
                            break;
                        }
                        let code = status.code().or_else(|| read_exit_code_sidecar(&exit_path));
                        scrub_log_file_in_place(&out_path);
                        scrub_log_file_in_place(&err_path);
                        let stdout_prev = read_preview_file(&out_path);
                        let stderr_prev = read_preview_file(&err_path);
                        let reason = if code.is_some() {
                            "process_exited"
                        } else {
                            "process_exited_unknown_status"
                        };
                        let (next_state, fin_ts, tripped) = finalize_worker_completion(
                            &self.home,
                            &dispatch,
                            code,
                            reason,
                            stdout_prev.as_deref(),
                            stderr_prev.as_deref(),
                        )?;
                        dispatch.state = next_state;
                        dispatch.liveness = LivenessVerdict::Exited;
                        dispatch.liveness_reason = Some(reason.to_string());
                        dispatch.exit_code = code;
                        dispatch.stdout_preview = stdout_prev;
                        dispatch.stderr_preview = stderr_prev;
                        dispatch.finished_at = Some(fin_ts);
                        if matches!(code, Some(126 | 127)) && tripped {
                            return Err(BotsError::InvalidArg(format!(
                                "worker start failed (exit={code:?}, circuit_broken=true)"
                            )));
                        }
                        break;
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(15)),
                    Err(_) => break,
                }
            }
            if !reaped {
                // Reap the direct child in long-lived callers/tests to avoid `<defunct>` zombies
                // without interfering with detached CLI exit-sidecar persistence when the CLI exits.
                let _ = thread::Builder::new()
                    .name(format!("jeo-reap-{}", dispatch.id))
                    .spawn(move || {
                        let _ = child.wait();
                    });
            }
        }

        Ok(dispatch)
    }

    pub fn orch_worker_list(&self, run_id: Option<&str>) -> Result<Vec<WorkerDispatch>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_worker_dispatches(run_id)?)
    }

    pub fn orch_worker_status(&self, dispatch_id: &str) -> Result<WorkerDispatch, BotsError> {
        let db = self.home.open_db()?;
        let mut w = db.get_worker_dispatch(dispatch_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("worker dispatch '{dispatch_id}' not found"))
        })?;
        drop(db);
        let (out_path, err_path, exit_path) = worker_log_paths(&self.home, &w.id);

        if w.state.is_active() {
            // P1: treat any `starting` row with no PID older than 60s as interrupted/failed.
            if w.state == WorkerDispatchState::Starting
                && w.pid.is_none()
                && is_stale_starting(&w.started_at, STALE_STARTING_TIMEOUT_SECS)
            {
                let stdout_prev = read_preview_file(&out_path);
                let stderr_prev = read_preview_file(&err_path);
                let (next_state, fin, _) = finalize_worker_completion(
                    &self.home,
                    &w,
                    None,
                    "start_interrupted",
                    stdout_prev.as_deref(),
                    stderr_prev.as_deref(),
                )?;
                w.state = next_state;
                w.liveness = LivenessVerdict::Exited;
                w.liveness_reason = Some("start_interrupted".to_string());
                w.finished_at = Some(fin);
                if stdout_prev.is_some() {
                    w.stdout_preview = stdout_prev;
                }
                if stderr_prev.is_some() {
                    w.stderr_preview = stderr_prev;
                }
                return Ok(w);
            }
            let (verdict, reason) = probe_worker_liveness(&w);
            match verdict {
                LivenessVerdict::Live => {
                    // N4: read-only preview redaction while live (never truncate/rewrite active log).
                    let stdout_prev = read_preview_file(&out_path);
                    let stderr_prev = read_preview_file(&err_path);
                    // M14: only write SQLite (which bumps updated_at / SSE) when something changed.
                    let changed = w.state != WorkerDispatchState::Running
                        || w.liveness != LivenessVerdict::Live
                        || w.liveness_reason.as_deref() != Some(reason.as_str())
                        || (stdout_prev.is_some() && stdout_prev != w.stdout_preview)
                        || (stderr_prev.is_some() && stderr_prev != w.stderr_preview);
                    if changed {
                        let db = self.home.open_db()?;
                        db.update_worker_dispatch_runtime(
                            &w.id,
                            WorkerDispatchState::Running,
                            LivenessVerdict::Live,
                            Some(&reason),
                            None,
                            stdout_prev.as_deref(),
                            stderr_prev.as_deref(),
                            None,
                        )?;
                    }
                    w.state = WorkerDispatchState::Running;
                    w.liveness = LivenessVerdict::Live;
                    w.liveness_reason = Some(reason);
                    if stdout_prev.is_some() {
                        w.stdout_preview = stdout_prev;
                    }
                    if stderr_prev.is_some() {
                        w.stderr_preview = stderr_prev;
                    }
                }
                LivenessVerdict::Exited => {
                    // N4: atomically scrub log files strictly after the worker has exited.
                    scrub_log_file_in_place(&out_path);
                    scrub_log_file_in_place(&err_path);
                    let stdout_prev = read_preview_file(&out_path);
                    let stderr_prev = read_preview_file(&err_path);
                    // H3: read exact exit code from sidecar; missing code is NEVER treated as Succeeded.
                    let exit_code = w.exit_code.or_else(|| read_exit_code_sidecar(&exit_path));
                    let fin_reason = if exit_code.is_some() {
                        reason.as_str()
                    } else {
                        "process_exited_unknown_status"
                    };
                    let (next_state, fin, _) = finalize_worker_completion(
                        &self.home,
                        &w,
                        exit_code,
                        fin_reason,
                        stdout_prev.as_deref(),
                        stderr_prev.as_deref(),
                    )?;
                    w.state = next_state;
                    w.liveness = LivenessVerdict::Exited;
                    w.liveness_reason = Some(fin_reason.to_string());
                    w.exit_code = exit_code;
                    w.finished_at = Some(fin);
                    if stdout_prev.is_some() {
                        w.stdout_preview = stdout_prev;
                    }
                    if stderr_prev.is_some() {
                        w.stderr_preview = stderr_prev;
                    }
                }
                LivenessVerdict::Unverifiable => {
                    // N4: read-only preview redaction; never transition to Exited on Unverifiable!
                    let stdout_prev = read_preview_file(&out_path);
                    let stderr_prev = read_preview_file(&err_path);
                    let changed = w.liveness != LivenessVerdict::Unverifiable
                        || w.liveness_reason.as_deref() != Some(reason.as_str())
                        || (stdout_prev.is_some() && stdout_prev != w.stdout_preview)
                        || (stderr_prev.is_some() && stderr_prev != w.stderr_preview);
                    if changed {
                        let db = self.home.open_db()?;
                        db.update_worker_dispatch_runtime(
                            &w.id,
                            w.state,
                            LivenessVerdict::Unverifiable,
                            Some(&reason),
                            None,
                            stdout_prev.as_deref(),
                            stderr_prev.as_deref(),
                            None,
                        )?;
                    }
                    w.liveness = LivenessVerdict::Unverifiable;
                    w.liveness_reason = Some(reason);
                    if stdout_prev.is_some() {
                        w.stdout_preview = stdout_prev;
                    }
                    if stderr_prev.is_some() {
                        w.stderr_preview = stderr_prev;
                    }
                }
            }
        }
        Ok(w)
    }

    pub fn orch_worker_stop(&self, dispatch_id: &str) -> Result<WorkerStopResult, BotsError> {
        let db = self.home.open_db()?;
        let mut w = db.get_worker_dispatch(dispatch_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("worker dispatch '{dispatch_id}' not found"))
        })?;
        drop(db);
        if !w.state.is_active() {
            return Ok(WorkerStopResult {
                dispatch: w,
                signal_sent: false,
                already_exited: true,
            });
        }
        let Some(pgid) = w.pgid.or(w.pid) else {
            return Err(BotsError::InvalidArg(format!(
                "worker '{dispatch_id}' has no recorded PGID/PID; cannot safely stop"
            )));
        };
        if pgid <= 1 || pgid > i32::MAX as u32 {
            return Err(BotsError::InvalidArg(format!(
                "refusing to signal unsafe PGID {pgid}"
            )));
        }
        let (before_verdict, before_reason) = probe_worker_liveness(&w);
        if before_verdict == LivenessVerdict::Unverifiable {
            return Err(BotsError::InvalidArg(format!(
                "refusing to stop worker '{dispatch_id}': liveness is unverifiable ({before_reason})"
            )));
        }
        let already_exited = before_verdict == LivenessVerdict::Exited;
        let mut signal_sent = false;
        if !already_exited {
            match signal_process_group_esrch(pgid, "TERM") {
                Ok(true) => signal_sent = true,
                Ok(false) => {
                    return Err(BotsError::InvalidArg(format!(
                        "refusing to signal invalid or caller process group {pgid}"
                    )));
                }
                Err(e) => return Err(BotsError::InvalidArg(format!("SIGTERM failed: {e}"))),
            }
            for _ in 0..10 {
                let (v, _) = probe_pgid_liveness(pgid);
                if v == LivenessVerdict::Exited {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let (mid_v, _) = probe_pgid_liveness(pgid);
            if mid_v != LivenessVerdict::Exited {
                match signal_process_group_esrch(pgid, "KILL") {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(BotsError::InvalidArg(format!(
                            "refusing to SIGKILL invalid or caller process group {pgid}"
                        )));
                    }
                    Err(e) => return Err(BotsError::InvalidArg(format!("SIGKILL failed: {e}"))),
                }
                for _ in 0..15 {
                    let (v, _) = probe_pgid_liveness(pgid);
                    if v == LivenessVerdict::Exited {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let (post_v, _) = probe_pgid_liveness(pgid);
                if post_v == LivenessVerdict::Live {
                    let _ = signal_process_group_esrch(pgid, "KILL");
                    thread::sleep(Duration::from_millis(100));
                }
            }
            // H7: confirm the ENTIRE process group exited before writing Stopped/Exited.
            let (final_v, final_r) = probe_pgid_liveness(pgid);
            if final_v != LivenessVerdict::Exited {
                return Err(BotsError::InvalidArg(format!(
                    "worker '{dispatch_id}' process group -{pgid} did not exit after TERM/KILL ({final_v}: {final_r})"
                )));
            }
        }
        let (out_path, err_path, exit_path) = worker_log_paths(&self.home, &w.id);
        scrub_log_file_in_place(&out_path);
        scrub_log_file_in_place(&err_path);
        let stdout_prev = read_preview_file(&out_path);
        let stderr_prev = read_preview_file(&err_path);
        let exit_code = w.exit_code.or_else(|| read_exit_code_sidecar(&exit_path));
        let fin = now_iso();
        let db = self.home.open_db()?;
        let won = db.finalize_worker_dispatch_if_active(
            &w.id,
            WorkerDispatchState::Stopped,
            LivenessVerdict::Exited,
            Some("stopped_by_pgid_signal"),
            exit_code,
            stdout_prev.as_deref(),
            stderr_prev.as_deref(),
            &fin,
        )?;
        if !won {
            let cur = db.get_worker_dispatch(&w.id)?.unwrap_or(w);
            let phost_w = jeo_bot_plugins::PluginHost::new(self.home.clone());
            let _ = phost_w.dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnWorkerEvent,
                serde_json::json!({ "action": "stop", "dispatch_id": cur.id, "already_exited": true }),
            );
            return Ok(WorkerStopResult {
                dispatch: cur,
                signal_sent,
                already_exited: true,
            });
        }
        let _ = db.update_orch_task_status_and_failures(
            &w.task_id,
            OrchTaskStatus::Failed,
            0,
            Some("stopped"),
        );
        let _ = db.insert_agent_mail(&NewAgentMailInput {
            run_id: Some(w.run_id.clone()),
            task_id: Some(w.task_id.clone()),
            dispatch_id: Some(w.id.clone()),
            item_id: w.item_id,
            thread_id: Some(format!("dispatch:{}", w.id)),
            chat_id: None,
            reply_to_id: None,
            from_addr: "system:orchestrator".to_string(),
            to_addr: format!("bot:{}", w.bot_slug),
            resolved_targets: vec![format!("bot:{}", w.bot_slug)],
            kind: AgentMailKind::Cancel,
            priority: MailPriority::Normal,
            subject: format!("Worker {} stopped", w.id),
            body: format!("Process group -{pgid} terminated (already_exited={already_exited})."),
            payload_json: None,
        });
        w.state = WorkerDispatchState::Stopped;
        w.liveness = LivenessVerdict::Exited;
        w.liveness_reason = Some("stopped_by_pgid_signal".to_string());
        w.exit_code = exit_code;
        w.finished_at = Some(fin);
        let phost_w = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let _ = phost_w.dispatch_hook(
            jeo_bot_types::PluginHookEvent::OnWorkerEvent,
            serde_json::json!({
                "action": "stop",
                "dispatch_id": w.id,
                "bot": w.bot_slug,
                "already_exited": false
            }),
        );
        Ok(WorkerStopResult {
            dispatch: w,
            signal_sent,
            already_exited,
        })
    }

    pub fn sweep_worker_liveness(&self) -> Result<usize, BotsError> {
        let workers = self.orch_worker_list(None)?;
        let mut refreshed = 0usize;
        for w in workers {
            if w.state.is_active() {
                if let Ok(updated) = self.orch_worker_status(&w.id) {
                    if updated.state != w.state
                        || updated.liveness != w.liveness
                        || updated.liveness_reason != w.liveness_reason
                    {
                        refreshed += 1;
                    }
                }
            }
        }
        Ok(refreshed)
    }

    pub fn orch_mail_send(&self, req: &MailSendRequest) -> Result<AgentMail, BotsError> {
        let mut resolved_chat_id: Option<String> = None;
        if let Some(ref chat_spec) = req.chat {
            let cs = chat_spec.trim();
            if cs.eq_ignore_ascii_case("new") {
                let target_bot = req.to_addr.strip_prefix("bot:").unwrap_or("").trim();
                if target_bot.is_empty() {
                    return Err(BotsError::InvalidArg(
                        "--chat new requires a valid bot:<slug> target".into(),
                    ));
                }
                let _ = self.show_bot(target_bot)?;
                let hc = self.home_chat_new(
                    target_bot,
                    "owner",
                    "owner",
                    (!req.subject.trim().is_empty()).then_some(req.subject.as_str()),
                )?;
                resolved_chat_id = Some(hc.id);
            } else if !cs.is_empty() {
                if req.thread_id.as_deref() == Some(cs) {
                    return Err(BotsError::InvalidArg(
                        "refusing to send mail into the current chat".into(),
                    ));
                }
                let db_chat = self.home.open_db()?;
                let Some(hc) = db_chat.get_bot_home_chat(cs)? else {
                    return Err(BotsError::InvalidArg(format!("home chat '{cs}' not found")));
                };
                // L-N17: Refuse cross-bot chat IDs when targeting a specific `bot:<slug>`.
                if let Some(target_bot) = req.to_addr.strip_prefix("bot:").map(str::trim) {
                    if !target_bot.is_empty() && !hc.bot_slug.eq_ignore_ascii_case(target_bot) {
                        return Err(BotsError::InvalidArg(format!(
                            "cross-bot chat refused: chat '{cs}' belongs to bot '{}' not '{target_bot}'",
                            hc.bot_slug
                        )));
                    }
                }
                resolved_chat_id = Some(cs.to_string());
            }
        }
        let target =
            parse_mail_target(&req.to_addr).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let db = self.home.open_db()?;
        let mut session_delivery_id: Option<String> = None;
        let resolved_targets: Vec<String> = match target {
            MailTarget::Direct(addr) => vec![addr],
            MailTarget::All => {
                let mut set = std::collections::BTreeSet::new();
                if let Ok(bots) = self.home.list_bots() {
                    for b in bots {
                        set.insert(format!("bot:{}", b.slug));
                    }
                }
                if let Ok(workers) = db.list_worker_dispatches(req.run_id.as_deref()) {
                    for w in workers {
                        if w.state.is_active() {
                            set.insert(format!("worker:{}", w.id));
                        }
                    }
                }
                set.into_iter().collect()
            }
            MailTarget::Idle => {
                let busy_bots: std::collections::BTreeSet<String> = db
                    .list_worker_dispatches(req.run_id.as_deref())?
                    .into_iter()
                    .filter(|w| w.state.is_active())
                    .map(|w| w.bot_slug)
                    .collect();
                let mut idle = Vec::new();
                if let Ok(bots) = self.home.list_bots() {
                    for b in bots {
                        if !b.paused && !busy_bots.contains(&b.slug) {
                            idle.push(format!("bot:{}", b.slug));
                        }
                    }
                }
                idle
            }
            MailTarget::Worktree(wt_id) => {
                let mut targets = Vec::new();
                if let Ok(workers) = db.list_worker_dispatches(req.run_id.as_deref()) {
                    for w in workers {
                        if w.worktree_id.as_deref() == Some(wt_id.as_str()) {
                            targets.push(format!("worker:{}", w.id));
                        }
                    }
                }
                if targets.is_empty() {
                    if let Ok(Some(wt)) = db.get_managed_worktree(&wt_id) {
                        if let Some(slug) = wt.bot_slug {
                            targets.push(format!("bot:{slug}"));
                        }
                    }
                }
                targets
            }
            MailTarget::Session(sid) => {
                let formatted = format!("session:{sid}");
                session_delivery_id = Some(sid);
                vec![formatted]
            }
        };

        let mut payload_json = req.payload_json.clone();
        if let Some(ref cid) = resolved_chat_id {
            let mut obj = payload_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            obj.insert(
                "chat_id".to_string(),
                serde_json::Value::String(cid.clone()),
            );
            payload_json = Some(serde_json::Value::Object(obj).to_string());
        }
        if let Some(sid) = session_delivery_id {
            drop(db);
            let prompt_body = if req.body.trim().is_empty() {
                req.subject.trim()
            } else {
                req.body.trim()
            };
            let caller_payload = payload_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
            let dry_run = caller_payload
                .as_ref()
                .and_then(|v| v.get("dry_run").and_then(serde_json::Value::as_bool))
                .unwrap_or(false);
            // M11: Reject stopped/missing sessions cleanly before persisting/losing mail.
            let db_chk = self.home.open_db()?;
            let target_sess = db_chk
                .get_provider_session(&sid)?
                .ok_or_else(|| BotsError::InvalidArg(format!("session '{sid}' not found")))?;
            drop(db_chk);
            if target_sess.state == jeo_bot_types::ProviderSessionState::Stopped {
                return Err(BotsError::InvalidArg(format!(
                    "session '{sid}' is stopped; resume it before sending mail"
                )));
            }
            let send_res = self.session_send(&crate::sessions::SessionSendRequest {
                session_id: sid.clone(),
                prompt: prompt_body.to_string(),
                pinned: false,
                dispatch_id: req.dispatch_id.clone(),
                confirm_owner: false,
                dry_run,
            })?;
            let mut meta = serde_json::Map::new();
            if let Some(cp) = caller_payload {
                meta.insert("caller_payload".to_string(), cp);
            }
            meta.insert(
                "session_delivery".to_string(),
                serde_json::json!({
                    "session_id": send_res.session.id,
                    "native_session_id": send_res.session.native_session_id,
                    "turn_count": send_res.session.turn_count,
                    "reply_preview": send_res.reply_text.chars().take(512).collect::<String>(),
                    "dry_run": send_res.dry_run,
                }),
            );
            payload_json = Some(serde_json::Value::Object(meta).to_string());
            let db = self.home.open_db()?;
            let mail = db.insert_agent_mail(&NewAgentMailInput {
                run_id: req.run_id.clone(),
                task_id: req.task_id.clone(),
                dispatch_id: req.dispatch_id.clone(),
                item_id: req.item_id,
                thread_id: req
                    .thread_id
                    .clone()
                    .or_else(|| resolved_chat_id.as_ref().map(|c| format!("chat:{c}")))
                    .or_else(|| Some(format!("session:{sid}"))),
                chat_id: resolved_chat_id.clone(),
                reply_to_id: req.reply_to_id,
                from_addr: req.from_addr.trim().to_string(),
                to_addr: req.to_addr.trim().to_string(),
                resolved_targets,
                kind: req.kind,
                priority: req.priority,
                subject: redact_secrets(req.subject.trim()).text,
                body: redact_secrets(req.body.trim()).text,
                payload_json,
            })?;
            return Ok(mail);
        }

        let mail = db.insert_agent_mail(&NewAgentMailInput {
            run_id: req.run_id.clone(),
            task_id: req.task_id.clone(),
            dispatch_id: req.dispatch_id.clone(),
            item_id: req.item_id,
            thread_id: req
                .thread_id
                .clone()
                .or_else(|| resolved_chat_id.as_ref().map(|c| format!("chat:{c}"))),
            chat_id: resolved_chat_id,
            reply_to_id: req.reply_to_id,
            from_addr: req.from_addr.trim().to_string(),
            to_addr: req.to_addr.trim().to_string(),
            resolved_targets,
            kind: req.kind,
            priority: req.priority,
            subject: redact_secrets(req.subject.trim()).text,
            body: redact_secrets(req.body.trim()).text,
            payload_json,
        })?;
        Ok(mail)
    }

    pub fn orch_mail_reply(
        &self,
        reply_to_id: u64,
        from_addr: &str,
        body: &str,
        priority: Option<MailPriority>,
    ) -> Result<AgentMail, BotsError> {
        let db = self.home.open_db()?;
        let orig = db
            .get_agent_mail(reply_to_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("mail #{reply_to_id} not found")))?;
        drop(db);
        self.orch_mail_send(&MailSendRequest {
            run_id: orig.run_id,
            task_id: orig.task_id,
            dispatch_id: orig.dispatch_id,
            item_id: orig.item_id,
            thread_id: orig
                .thread_id
                .or_else(|| Some(format!("mail:{reply_to_id}"))),
            reply_to_id: Some(reply_to_id),
            from_addr: from_addr.to_string(),
            to_addr: orig.from_addr,
            kind: AgentMailKind::Reply,
            priority: priority.unwrap_or(orig.priority),
            subject: if orig.subject.starts_with("Re:") {
                orig.subject
            } else {
                format!("Re: {}", orig.subject)
            },
            body: body.to_string(),
            payload_json: None,
            chat: None,
        })
    }

    pub fn orch_mail_list(
        &self,
        run_id: Option<&str>,
        to_filter: Option<&str>,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMail>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_agent_mail(run_id, to_filter, unread_only, limit)?)
    }

    /// Test helper to insert an unverifiable worker row for UI/unit verification.
    pub fn seed_worker_dispatch_for_test(&self, w: &WorkerDispatch) -> Result<(), BotsError> {
        let db = self.home.open_db()?;
        db.insert_worker_dispatch(w)?;
        Ok(())
    }

    pub fn max_delegation_depth() -> u32 {
        MAX_DELEGATION_DEPTH
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::BotHome;

    fn temp_orch() -> (std::path::PathBuf, BotOrchestrator, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "jeo-orch-rt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let wt = base.join("wt");
        let home = base.join("home");
        fs::create_dir_all(&wt).unwrap();
        fs::create_dir_all(&home).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(home));
        (base, orch, wt)
    }

    #[test]
    fn enforces_depth_cap_4_and_3_failure_circuit_breaker() {
        let (base, orch, wt) = temp_orch();
        let run = orch
            .orch_run_create("depth test", Some("alpha"), None)
            .unwrap();
        let mut parent_id: Option<String> = None;
        for depth in 0..=4 {
            let w = orch
                .orch_worker_start(&WorkerStartRequest {
                    run_id: Some(run.id.clone()),
                    task_id: None,
                    parent_dispatch_id: parent_id.clone(),
                    bot_slug: "alpha".into(),
                    agent: None,
                    command: "echo ok".into(),
                    worktree_id: None,
                    worktree_path: wt.to_string_lossy().to_string(),
                    item_id: None,
                    prompt: Some(format!("depth {depth}")),
                    wait: true,
                    force_supersede: false,
                    force_spawn_fail_for_test: false,
                    session_id: None,
                    space_slug: None,
                    confirm_owner: false,
                    dry_run: false,
                })
                .unwrap();
            assert_eq!(w.delegation_depth, depth);
            parent_id = Some(w.id);
        }
        // Depth 5 must fail.
        let err = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: Some(run.id.clone()),
                task_id: None,
                parent_dispatch_id: parent_id,
                bot_slug: "alpha".into(),
                agent: None,
                command: "echo nope".into(),
                worktree_id: None,
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some("depth 5".into()),
                wait: true,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap_err();
        assert!(err.to_string().contains("MAX_DELEGATION_DEPTH"), "{err}");

        // 3 consecutive start failures trip circuit breaker and emit high-priority Escalation mail
        let task = orch
            .orch_task_create(&run.id, "flaky", "fail", &[], 0, None, None)
            .unwrap();
        for i in 1..=3 {
            let res = orch.orch_worker_start(&WorkerStartRequest {
                run_id: Some(run.id.clone()),
                task_id: Some(task.id.clone()),
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "echo fail".into(),
                worktree_id: None,
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some(format!("attempt {i}")),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: true,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            });
            assert!(res.is_err());
        }
        let mail = orch.orch_mail_list(Some(&run.id), None, false, 20).unwrap();
        assert!(mail
            .iter()
            .any(|m| m.kind == AgentMailKind::Escalation && m.priority == MailPriority::High));
        // 4th attempt rejected immediately by tripped breaker
        let blocked = orch.orch_worker_start(&WorkerStartRequest {
            run_id: Some(run.id.clone()),
            task_id: Some(task.id),
            parent_dispatch_id: None,
            bot_slug: "alpha".into(),
            agent: None,
            command: "echo ok".into(),
            worktree_id: None,
            worktree_path: wt.to_string_lossy().to_string(),
            item_id: None,
            prompt: Some("attempt 4".into()),
            wait: false,
            force_supersede: false,
            force_spawn_fail_for_test: false,
            session_id: None,
            space_slug: None,
            confirm_owner: false,
            dry_run: false,
        });
        assert!(blocked.unwrap_err().to_string().contains("circuit breaker"));

        // M3: real nonexistent binary (exit 127) trips circuit breaker after 3 failures
        let task127 = orch
            .orch_task_create(&run.id, "missing-bin", "run missing", &[], 0, None, None)
            .unwrap();
        for _ in 0..3 {
            let _ = orch.orch_worker_start(&WorkerStartRequest {
                run_id: Some(run.id.clone()),
                task_id: Some(task127.id.clone()),
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "/no/such/jeo_bot_binary_xyz".into(),
                worktree_id: None,
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some("missing".into()),
                wait: true,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            });
        }
        let db = orch.home.open_db().unwrap();
        let t127_after = db.get_orch_task(&task127.id).unwrap().unwrap();
        assert_eq!(t127_after.status, OrchTaskStatus::CircuitBroken);
        assert_eq!(t127_after.consecutive_start_failures, 3);

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn pgid_stop_and_three_verdict_liveness_and_mail_kinds() {
        let (base, orch, wt) = temp_orch();
        // H2: safe PGID guard refuses 0, 1, u32::MAX, and caller PGID without signalling.
        assert_eq!(signal_process_group_esrch(0, "TERM"), Ok(false));
        assert_eq!(signal_process_group_esrch(1, "TERM"), Ok(false));
        assert_eq!(signal_process_group_esrch(u32::MAX, "TERM"), Ok(false));
        let my_pgid = current_process_pgid().expect("caller pgid");
        assert_eq!(signal_process_group_esrch(my_pgid, "TERM"), Ok(false));
        let bad_run = orch
            .orch_run_create("bad-pgid", Some("alpha"), None)
            .unwrap();
        let bad_task = orch
            .orch_task_create(&bad_run.id, "bad", "bad", &[], 0, None, None)
            .unwrap();
        let ts = now_iso();
        orch.seed_worker_dispatch_for_test(&WorkerDispatch {
            id: "wrk_bad_pgid_1".into(),
            run_id: bad_run.id.clone(),
            task_id: bad_task.id,
            parent_dispatch_id: None,
            delegation_depth: 0,
            bot_slug: "alpha".into(),
            agent: None,
            command: "nop".into(),
            worktree_id: None,
            worktree_path: wt.to_string_lossy().to_string(),
            item_id: None,
            pid: Some(1),
            pgid: Some(1),
            proc_start_time: None,
            state: WorkerDispatchState::Running,
            liveness: LivenessVerdict::Unverifiable,
            liveness_reason: Some("permission_denied".into()),
            exit_code: None,
            stdout_preview: None,
            stderr_preview: None,
            started_at: ts.clone(),
            updated_at: ts,
            finished_at: None,
        })
        .unwrap();
        assert!(orch.orch_worker_stop("wrk_bad_pgid_1").is_err());

        // Liveness verdicts
        let (v_missing, _) = probe_pid_liveness(None, false);
        assert_eq!(v_missing, LivenessVerdict::Unverifiable);
        let (v_remote, _) = probe_pid_liveness(Some(1), true);
        assert_eq!(v_remote, LivenessVerdict::Unverifiable);
        let (v_gone, _) = probe_pid_liveness(Some(999_991), false);
        assert_eq!(v_gone, LivenessVerdict::Exited);

        // Start a detached worker spawning a grandchild and stop via PGID
        let w = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: None,
                task_id: None,
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "sleep 30 & wait".into(),
                worktree_id: Some("wt-test".into()),
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some("sleeper".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap();
        assert_eq!(w.liveness, LivenessVerdict::Live);
        let live_check = orch.orch_worker_status(&w.id).unwrap();
        assert_eq!(live_check.liveness, LivenessVerdict::Live);

        // L9: second live worker on the same task is refused unless forced
        let dup_err = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: Some(w.run_id.clone()),
                task_id: Some(w.task_id.clone()),
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "echo second".into(),
                worktree_id: Some("wt-test".into()),
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some("second".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap_err();
        assert!(dup_err.to_string().contains("already has active worker"));

        let stopped = orch.orch_worker_stop(&w.id).unwrap();
        assert!(stopped.signal_sent);
        assert_eq!(stopped.dispatch.state, WorkerDispatchState::Stopped);
        assert_eq!(stopped.dispatch.liveness, LivenessVerdict::Exited);

        // H3 + L5: detached worker exit 7 records Failed (never Succeeded) and 0600 redacted log
        let w7 = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: None,
                task_id: None,
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "echo api_key=supersecretvalue999; echo boom >&2; exit 7".into(),
                worktree_id: None,
                worktree_path: wt.to_string_lossy().to_string(),
                item_id: None,
                prompt: Some("fail7".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap();
        let mut final_w7 = w7.clone();
        for _ in 0..25 {
            thread::sleep(Duration::from_millis(80));
            final_w7 = orch.orch_worker_status(&w7.id).unwrap();
            if !final_w7.state.is_active() {
                break;
            }
        }
        assert_eq!(final_w7.state, WorkerDispatchState::Failed);
        assert_eq!(final_w7.exit_code, Some(7));
        let (out7, _, _) = worker_log_paths(&orch.home, &w7.id);
        let out_txt = fs::read_to_string(&out7).unwrap();
        assert!(!out_txt.contains("supersecretvalue999"), "{out_txt}");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&out7).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(orch.home.workers_dir())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );

        // Test all 9 mail kinds + group targets
        for kind in AgentMailKind::ALL {
            let m = orch
                .orch_mail_send(&MailSendRequest {
                    run_id: Some(w.run_id.clone()),
                    task_id: None,
                    dispatch_id: None,
                    item_id: None,
                    thread_id: None,
                    reply_to_id: None,
                    from_addr: "coord".into(),
                    to_addr: if kind == AgentMailKind::Status {
                        "@all".into()
                    } else if kind == AgentMailKind::Heartbeat {
                        "@idle".into()
                    } else {
                        "@worktree:wt-test".into()
                    },
                    kind,
                    priority: MailPriority::Normal,
                    subject: format!("msg {kind}"),
                    body: "hello".into(),
                    payload_json: None,
                    chat: None,
                })
                .unwrap();
            assert_eq!(m.kind, kind);
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn n1_n4_n5_n7_daemon_file_logs_no_nul_exclusive_insert_and_umask() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!(
            "jeo-orch-p3-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home_dir = base.join("home");
        let ws = base.join("ws");
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(home_dir));
        let wt_s = ws.to_string_lossy().to_string();

        // N1: daemon worker writes live file logs + .exit sidecar immediately while running
        let wd = orch
            .orch_worker_start_with_reaper(
                &WorkerStartRequest {
                    run_id: None,
                    task_id: None,
                    parent_dispatch_id: None,
                    bot_slug: "alpha".into(),
                    agent: None,
                    command: "echo tick-live-1; sleep 0.5; touch daemon_f.txt".into(),
                    worktree_id: None,
                    worktree_path: wt_s.clone(),
                    item_id: None,
                    prompt: Some("daemon-log".into()),
                    wait: false,
                    force_supersede: false,
                    force_spawn_fail_for_test: false,
                    session_id: None,
                    space_slug: None,
                    confirm_owner: false,
                    dry_run: false,
                },
                true,
                None,
            )
            .unwrap();
        let mut saw_live_preview = false;
        for _ in 0..10 {
            let st = orch.orch_worker_status(&wd.id).unwrap();
            if st
                .stdout_preview
                .as_deref()
                .is_some_and(|p| p.contains("tick-live-1"))
            {
                saw_live_preview = true;
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        assert!(
            saw_live_preview,
            "daemon worker must expose live file preview while running"
        );
        let mut wd_fin = wd.clone();
        for _ in 0..30 {
            wd_fin = orch.orch_worker_status(&wd.id).unwrap();
            if !wd_fin.state.is_active() {
                break;
            }
            thread::sleep(Duration::from_millis(60));
        }
        assert_eq!(wd_fin.state, WorkerDispatchState::Succeeded);
        assert_eq!(wd_fin.exit_code, Some(0));
        let (_, _, exit_d) = worker_log_paths(&orch.home, &wd.id);
        assert_eq!(read_exit_code_sidecar(&exit_d), Some(0));
        assert_eq!(
            fs::metadata(&exit_d).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // N7: detached worker preserves caller umask for user-created files
        let wdet = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: None,
                task_id: None,
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "touch detached_f.txt".into(),
                worktree_id: None,
                worktree_path: wt_s.clone(),
                item_id: None,
                prompt: Some("umask".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap();
        for _ in 0..25 {
            if !orch.orch_worker_status(&wdet.id).unwrap().state.is_active() {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let d_mode = fs::metadata(ws.join("daemon_f.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let det_mode = fs::metadata(ws.join("detached_f.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(d_mode, det_mode);

        // N4: live polling leaves 0 NUL bytes and redacts email strictly post-exit
        let w_nul = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: None,
                task_id: None,
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command:
                    "for i in 1 2 3 4 5 6; do echo line-$i alice@example.invalid; sleep 0.1; done"
                        .into(),
                worktree_id: None,
                worktree_path: wt_s.clone(),
                item_id: None,
                prompt: Some("n4".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap();
        for _ in 0..30 {
            let st = orch.orch_worker_status(&w_nul.id).unwrap();
            if let Some(ref p) = st.stdout_preview {
                assert!(!p.contains("alice@example.invalid"));
            }
            if !st.state.is_active() {
                break;
            }
            thread::sleep(Duration::from_millis(70));
        }
        let (out_nul, _, _) = worker_log_paths(&orch.home, &w_nul.id);
        let raw_nul = fs::read(&out_nul).unwrap();
        assert!(!raw_nul.contains(&0u8), "log must contain zero NUL bytes");
        let txt_nul = String::from_utf8_lossy(&raw_nul);
        assert!(!txt_nul.contains("alice@example.invalid"));
        for i in 1..=6 {
            assert!(txt_nul.contains(&format!("line-{i}")));
        }

        // N5: 6 concurrent starts on one task allow strictly 1 worker
        let run = orch
            .orch_run_create("n5-race", Some("alpha"), None)
            .unwrap();
        let ts = now_iso();
        orch.home
            .open_db()
            .unwrap()
            .insert_orch_task(&OrchTask {
                id: "task_n5_race".into(),
                run_id: run.id.clone(),
                title: "n5".into(),
                prompt: "sleep".into(),
                deps: vec![],
                status: OrchTaskStatus::Ready,
                delegation_depth: 0,
                consecutive_start_failures: 0,
                item_id: None,
                worktree_id: None,
                parent_bot_slug: Some("alpha".into()),
                result_summary: None,
                created_at: ts.clone(),
                updated_at: ts,
            })
            .unwrap();
        let mut handles = Vec::new();
        for _ in 0..6 {
            let h = orch.home.clone();
            let rid = run.id.clone();
            let wtp = wt_s.clone();
            handles.push(thread::spawn(move || {
                BotOrchestrator::new(h).orch_worker_start(&WorkerStartRequest {
                    run_id: Some(rid),
                    task_id: Some("task_n5_race".into()),
                    parent_dispatch_id: None,
                    bot_slug: "alpha".into(),
                    agent: None,
                    command: "sleep 10".into(),
                    worktree_id: None,
                    worktree_path: wtp,
                    item_id: None,
                    prompt: Some("race".into()),
                    wait: false,
                    force_supersede: false,
                    force_spawn_fail_for_test: false,
                    session_id: None,
                    space_slug: None,
                    confirm_owner: false,
                    dry_run: false,
                })
            }));
        }
        let mut winners = Vec::new();
        let mut losers = 0usize;
        for h in handles {
            match h.join().unwrap() {
                Ok(w) => winners.push(w),
                Err(_) => losers += 1,
            }
        }
        assert_eq!(winners.len(), 1, "expected strictly 1 winner");
        assert_eq!(losers, 5, "expected strictly 5 rejected starts");
        let _ = orch.orch_worker_stop(&winners[0].id);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn wave2_d0_p1_stale_starting_p2_single_finalizer_p3_inherit_run() {
        let base = std::env::temp_dir().join(format!(
            "jeo-orch-w2-d0-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home_dir = base.join("home");
        let ws = base.join("ws");
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(home_dir));
        let wt_s = ws.to_string_lossy().to_string();

        // P3: --task without --run/--parent inherits task's run_id and creates no orphan run
        let run = orch
            .orch_run_create("p3-parent-run", Some("alpha"), None)
            .unwrap();
        let task = orch
            .orch_task_create(&run.id, "p3-task", "echo ok", &[], 0, None, None)
            .unwrap();
        let w_p3 = orch
            .orch_worker_start(&WorkerStartRequest {
                run_id: None,
                task_id: Some(task.id.clone()),
                parent_dispatch_id: None,
                bot_slug: "alpha".into(),
                agent: None,
                command: "sleep 10".into(),
                worktree_id: None,
                worktree_path: wt_s.clone(),
                item_id: None,
                prompt: Some("inherit".into()),
                wait: false,
                force_supersede: false,
                force_spawn_fail_for_test: false,
                session_id: None,
                space_slug: None,
                confirm_owner: false,
                dry_run: false,
            })
            .unwrap();
        assert_eq!(w_p3.run_id, run.id);
        // Conflicting second start without --run must NOT create an orphan run either
        let conflict = orch.orch_worker_start(&WorkerStartRequest {
            run_id: None,
            task_id: Some(task.id.clone()),
            parent_dispatch_id: None,
            bot_slug: "alpha".into(),
            agent: None,
            command: "sleep 10".into(),
            worktree_id: None,
            worktree_path: wt_s.clone(),
            item_id: None,
            prompt: Some("conflict".into()),
            wait: false,
            force_supersede: false,
            force_spawn_fail_for_test: false,
            session_id: None,
            space_slug: None,
            confirm_owner: false,
            dry_run: false,
        });
        assert!(matches!(conflict, Err(BotsError::Conflict(_))));
        assert_eq!(orch.orch_run_list(20).unwrap().len(), 1);
        let _ = orch.orch_worker_stop(&w_p3.id);

        // P1: starting row with pid=None older than 60s transitions to Failed(start_interrupted)
        let db = orch.home.open_db().unwrap();
        let stale_ts = (chrono::Utc::now() - chrono::Duration::seconds(120)).to_rfc3339();
        let stale_task = orch
            .orch_task_create(&run.id, "p1-stale", "stale", &[], 0, None, None)
            .unwrap();
        let stale_w = WorkerDispatch {
            id: "wrk_p1_stale".into(),
            run_id: run.id.clone(),
            task_id: stale_task.id.clone(),
            parent_dispatch_id: None,
            delegation_depth: 0,
            bot_slug: "alpha".into(),
            agent: None,
            command: "echo never".into(),
            worktree_id: None,
            worktree_path: wt_s.clone(),
            item_id: None,
            pid: None,
            pgid: None,
            proc_start_time: None,
            state: WorkerDispatchState::Starting,
            liveness: LivenessVerdict::Unverifiable,
            liveness_reason: Some("starting".into()),
            exit_code: None,
            stdout_preview: None,
            stderr_preview: None,
            started_at: stale_ts.clone(),
            updated_at: stale_ts,
            finished_at: None,
        };
        db.insert_worker_dispatch_exclusive(&stale_w, false)
            .unwrap()
            .unwrap();
        drop(db);
        let swept = orch.orch_worker_status("wrk_p1_stale").unwrap();
        assert_eq!(swept.state, WorkerDispatchState::Failed);
        assert_eq!(swept.liveness, LivenessVerdict::Exited);
        assert_eq!(swept.liveness_reason.as_deref(), Some("start_interrupted"));

        // P2: 6 parallel finalizers on an exited-127 dispatch produce strictly 1 mail & 1 failure increment
        let p2_task = orch
            .orch_task_create(&run.id, "p2-race", "race", &[], 0, None, None)
            .unwrap();
        let ts_now = now_iso();
        let p2_w = WorkerDispatch {
            id: "wrk_p2_race".into(),
            run_id: run.id.clone(),
            task_id: p2_task.id.clone(),
            parent_dispatch_id: None,
            delegation_depth: 0,
            bot_slug: "alpha".into(),
            agent: None,
            command: "missing-bin".into(),
            worktree_id: None,
            worktree_path: wt_s,
            item_id: None,
            pid: None,
            pgid: None,
            proc_start_time: None,
            state: WorkerDispatchState::Running,
            liveness: LivenessVerdict::Live,
            liveness_reason: Some("process_alive".into()),
            exit_code: None,
            stdout_preview: None,
            stderr_preview: None,
            started_at: ts_now.clone(),
            updated_at: ts_now,
            finished_at: None,
        };
        orch.home
            .open_db()
            .unwrap()
            .insert_worker_dispatch_exclusive(&p2_w, false)
            .unwrap()
            .unwrap();
        let mut handles = Vec::new();
        for _ in 0..6 {
            let h = orch.home.clone();
            let d = p2_w.clone();
            handles.push(thread::spawn(move || {
                finalize_worker_completion(&h, &d, Some(127), "process_exited", None, Some("nf"))
            }));
        }
        for h in handles {
            h.join().unwrap().unwrap();
        }
        let db = orch.home.open_db().unwrap();
        let mails: Vec<_> = db
            .list_agent_mail(Some(&run.id), None, false, 50)
            .unwrap()
            .into_iter()
            .filter(|m| m.dispatch_id.as_deref() == Some("wrk_p2_race"))
            .collect();
        assert_eq!(mails.len(), 1, "expected strictly 1 completion mail");
        assert_eq!(
            db.get_orch_task(&p2_task.id)
                .unwrap()
                .unwrap()
                .consecutive_start_failures,
            1,
            "expected strictly 1 failure increment"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn r3_l1_denied_worker_start_leaves_no_orphan_runs_or_tasks() {
        use std::os::unix::fs::PermissionsExt;
        let (base, orch, wt) = temp_orch();
        let plug_dir = base.join("deny-worker-plug");
        fs::create_dir_all(&plug_dir).unwrap();
        let worker_py = plug_dir.join("deny.py");
        fs::write(
            &worker_py,
            "#!/usr/bin/env python3\nimport json, sys\nfor line in sys.stdin:\n    r = json.loads(line)\n    print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':{'allow':False,'reason':'blocked'}}), flush=True)\n",
        )
        .unwrap();
        fs::set_permissions(&worker_py, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            plug_dir.join("jeo-plugin.json"),
            serde_json::json!({
                "manifestVersion": 2,
                "pluginApi": "1.0",
                "publisher": "acme",
                "id": "denyworker",
                "name": "DenyWorker",
                "version": "1.0.0",
                "execution": "trusted-worker",
                "worker": { "command": "deny.py", "env_allow": ["PATH"] },
                "hooks": [{ "event": "on_worker_event", "onError": "deny", "timeout_ms": 2000 }]
            })
            .to_string(),
        )
        .unwrap();
        let phost = jeo_bot_plugins::PluginHost::new(orch.home.clone());
        let rec = phost.install(&plug_dir).unwrap();
        phost.enable(&rec.plugin_key).unwrap();

        orch.create_bot(crate::CreateBotParams {
            name: "Alpha".into(),
            slug: Some("alpha".into()),
            description: Some("test".into()),
            access_mode: crate::AccessMode::Readonly,
            workspace: wt.clone(),
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let sess = orch
            .session_start(&crate::sessions::SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("codex".into()),
                model: None,
                account_id: None,
                worktree_path: Some(wt.to_string_lossy().to_string()),
                native_session_id: None,
                initial_prompt: None,
                pinned_rule: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        let db = orch.home.open_db().unwrap();
        let runs_before = db.list_orch_runs(50).unwrap().len();
        let tasks_before = db.list_orch_tasks(None).unwrap().len();
        drop(db);

        let e_cmd = orch
            .orch_worker_start(&WorkerStartRequest {
                bot_slug: "alpha".into(),
                command: "echo should-not-run".into(),
                worktree_path: wt.to_string_lossy().to_string(),
                prompt: Some("cmd denied".into()),
                dry_run: false,
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            e_cmd.to_string().contains("worker start blocked"),
            "{e_cmd}"
        );
        let e_sess = orch
            .orch_worker_start(&WorkerStartRequest {
                bot_slug: "alpha".into(),
                command: "echo unused".into(),
                worktree_path: wt.to_string_lossy().to_string(),
                prompt: Some("sess denied".into()),
                session_id: Some(sess.session.id),
                dry_run: true,
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            e_sess.to_string().contains("worker start blocked"),
            "{e_sess}"
        );

        let db = orch.home.open_db().unwrap();
        let runs_after = db.list_orch_runs(50).unwrap().len();
        let tasks_after = db.list_orch_tasks(None).unwrap().len();
        assert_eq!(runs_after, runs_before);
        assert_eq!(tasks_after, tasks_before);

        let _ = fs::remove_dir_all(&base);
    }
}
