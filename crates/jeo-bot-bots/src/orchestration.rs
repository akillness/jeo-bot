//! Structured orchestrator runtime: runs, tasks, supervised workers with POSIX PGID
//! isolation, 3-verdict liveness (`live | exited | unverifiable`), 3-failure circuit
//! breaker escalation, depth cap 4, and 9-kind Agent Mail with group targeting.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    build_bot_child_env, classify_liveness, evaluate_start_failure_circuit, parse_mail_target,
    redact_secrets, validate_delegation_depth, CircuitDecision, ProbeOutcome,
    MAX_CONSECUTIVE_START_FAILURES, MAX_DELEGATION_DEPTH,
};
use jeo_bot_store::{now_iso, random_hex, NewAgentMailInput};
use jeo_bot_types::{
    AgentMail, AgentMailKind, ItemState, LivenessVerdict, MailPriority, MailTarget, OrchRun,
    OrchRunStatus, OrchTask, OrchTaskStatus, WorkerDispatch, WorkerDispatchState,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const WORKER_PREVIEW_MAX_BYTES: usize = 2048;

#[derive(Debug, Clone)]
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
    pub wait: bool,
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

/// Safe zero-`unsafe` POSIX process-group signal helper (`kill -s <SIG> -- -<pgid>`).
/// Returns `Ok(true)` when the signal was delivered or the group already exited (ESRCH),
/// `Ok(false)` when invalid PGID, and `Err` on permission or spawn error.
#[cfg(unix)]
pub fn signal_process_group_esrch(pgid: u32, signal: &str) -> Result<bool, String> {
    if pgid == 0 {
        return Ok(false);
    }
    let kill_bin = resolve_kill_bin();
    let neg_pgid = format!("-{pgid}");
    let output = Command::new(kill_bin)
        .env("LC_ALL", "C")
        .args(["-s", signal, "--", &neg_pgid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to invoke kill: {e}"))?;
    if output.status.success() || is_esrch_stderr(&output.stderr) {
        return Ok(true);
    }
    // Fallback without `--` for strict POSIX kill implementations.
    let output2 = Command::new(kill_bin)
        .env("LC_ALL", "C")
        .args(["-s", signal, &neg_pgid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to invoke kill fallback: {e}"))?;
    if output2.status.success() || is_esrch_stderr(&output2.stderr) {
        return Ok(true);
    }
    if is_eperm_stderr(&output2.stderr) {
        return Err("permission_denied".to_string());
    }
    Err(String::from_utf8_lossy(&output2.stderr).trim().to_string())
}

#[cfg(not(unix))]
pub fn signal_process_group_esrch(_pgid: u32, _signal: &str) -> Result<bool, String> {
    Err("process_group_signal_unsupported".to_string())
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
        let output = match Command::new(kill_bin)
            .env("LC_ALL", "C")
            .args(["-0", &pid_s])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
        {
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
    Some(redact_secrets(&raw).text)
}

fn worker_log_paths(
    home: &jeo_bot_store::BotHome,
    dispatch_id: &str,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = home.workers_dir();
    (
        dir.join(format!("{dispatch_id}.out")),
        dir.join(format!("{dispatch_id}.err")),
    )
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

    pub fn orch_worker_start(&self, req: &WorkerStartRequest) -> Result<WorkerDispatch, BotsError> {
        if req.command.trim().is_empty() {
            return Err(BotsError::InvalidArg(
                "worker command must not be empty".into(),
            ));
        }
        let wt_path = Path::new(&req.worktree_path);
        if !wt_path.is_dir() {
            return Err(BotsError::InvalidArg(format!(
                "worktree path '{}' does not exist or is not a directory",
                req.worktree_path
            )));
        }

        let db = self.home.open_db()?;

        // Enforce MAX_DELEGATION_DEPTH = 4 using parent dispatch depth if provided.
        let delegation_depth = if let Some(ref parent_id) = req.parent_dispatch_id {
            let parent = db.get_worker_dispatch(parent_id)?.ok_or_else(|| {
                BotsError::InvalidArg(format!("parent dispatch '{parent_id}' not found"))
            })?;
            parent.delegation_depth.saturating_add(1)
        } else {
            0
        };
        if let Err(e) = validate_delegation_depth(delegation_depth) {
            return Err(BotsError::InvalidArg(e.to_string()));
        }

        // Ensure run exists (or create one automatically).
        let run_id = if let Some(ref rid) = req.run_id {
            if db.get_orch_run(rid)?.is_none() {
                return Err(BotsError::InvalidArg(format!("orch run '{rid}' not found")));
            }
            rid.clone()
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
                coordinator_id: Some(format!("bot:{}", req.bot_slug)),
                status: OrchRunStatus::Active,
                created_at: ts.clone(),
                updated_at: ts,
            })?;
            rid
        };

        // Ensure task exists (or create one automatically) and enforce circuit breaker.
        let mut task = if let Some(ref tid) = req.task_id {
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
                result_summary: None,
                created_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_orch_task(&created)?;
            created
        };

        let dispatch_id = format!("wrk_{}", &random_hex(6)?);
        let workers_dir = self.home.workers_dir();
        fs::create_dir_all(&workers_dir)?;
        let (out_path, err_path) = worker_log_paths(&self.home, &dispatch_id);

        // Prepare scrubbed child env.
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let mut extra = BTreeMap::new();
        extra.insert("JEO_BOT_RUN_ID".to_string(), Some(run_id.clone()));
        let child_env = build_bot_child_env(&base_env, &extra);

        let spawn_result: Result<std::process::Child, String> = if req.force_spawn_fail_for_test {
            Err("forced_spawn_failure_for_test".to_string())
        } else {
            let out_file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&out_path)?;
            let err_file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&err_path)?;

            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", &req.command])
                .current_dir(wt_path)
                .env_clear()
                .envs(&child_env)
                .stdin(Stdio::null())
                .stdout(Stdio::from(out_file))
                .stderr(Stdio::from(err_file));
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            cmd.spawn().map_err(|e| format!("spawn failed: {e}"))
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
                let failed_dispatch = WorkerDispatch {
                    id: dispatch_id.clone(),
                    run_id: run_id.clone(),
                    task_id: task.id.clone(),
                    parent_dispatch_id: req.parent_dispatch_id.clone(),
                    delegation_depth,
                    bot_slug: req.bot_slug.clone(),
                    agent: req.agent.clone(),
                    command: redact_secrets(&req.command).text,
                    worktree_id: req.worktree_id.clone(),
                    worktree_path: req.worktree_path.clone(),
                    item_id: req.item_id,
                    pid: None,
                    pgid: None,
                    state: WorkerDispatchState::Failed,
                    liveness: LivenessVerdict::Exited,
                    liveness_reason: Some(format!("spawn_failed:{spawn_err}")),
                    exit_code: None,
                    stdout_preview: None,
                    stderr_preview: Some(redact_secrets(&spawn_err).text),
                    started_at: ts.clone(),
                    updated_at: ts.clone(),
                    finished_at: Some(ts),
                };
                db.insert_worker_dispatch(&failed_dispatch)?;

                if tripped {
                    let _ = db.insert_agent_mail(&NewAgentMailInput {
                        run_id: Some(run_id),
                        task_id: Some(task.id.clone()),
                        dispatch_id: Some(dispatch_id),
                        item_id: req.item_id,
                        thread_id: Some(format!("task:{}", task.id)),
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
        let ts = now_iso();
        let mut dispatch = WorkerDispatch {
            id: dispatch_id.clone(),
            run_id: run_id.clone(),
            task_id: task.id.clone(),
            parent_dispatch_id: req.parent_dispatch_id.clone(),
            delegation_depth,
            bot_slug: req.bot_slug.clone(),
            agent: req.agent.clone(),
            command: redact_secrets(&req.command).text,
            worktree_id: req.worktree_id.clone(),
            worktree_path: req.worktree_path.clone(),
            item_id: req.item_id,
            pid: Some(pid),
            pgid: Some(pid),
            state: WorkerDispatchState::Running,
            liveness: LivenessVerdict::Live,
            liveness_reason: Some("process_alive".to_string()),
            exit_code: None,
            stdout_preview: None,
            stderr_preview: None,
            started_at: ts.clone(),
            updated_at: ts,
            finished_at: None,
        };
        db.insert_worker_dispatch(&dispatch)?;
        db.update_orch_task_status_and_failures(&task.id, OrchTaskStatus::Dispatched, 0, None)?;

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

        if req.wait {
            let status = child.wait()?;
            let code = status.code();
            let succeeded = status.success();
            let stdout_prev = read_preview_file(&out_path);
            let stderr_prev = read_preview_file(&err_path);
            let fin_ts = now_iso();
            let next_state = if succeeded {
                WorkerDispatchState::Succeeded
            } else {
                WorkerDispatchState::Failed
            };
            db.update_worker_dispatch_runtime(
                &dispatch.id,
                next_state,
                LivenessVerdict::Exited,
                Some("process_exited"),
                code,
                stdout_prev.as_deref(),
                stderr_prev.as_deref(),
                Some(&fin_ts),
            )?;
            db.update_orch_task_status_and_failures(
                &task.id,
                if succeeded {
                    OrchTaskStatus::Completed
                } else {
                    OrchTaskStatus::Failed
                },
                0,
                stdout_prev.as_deref().or(stderr_prev.as_deref()),
            )?;
            let _ = db.insert_agent_mail(&NewAgentMailInput {
                run_id: Some(run_id),
                task_id: Some(task.id),
                dispatch_id: Some(dispatch.id.clone()),
                item_id: req.item_id,
                thread_id: Some(format!("dispatch:{}", dispatch.id)),
                reply_to_id: None,
                from_addr: format!("worker:{}", dispatch.id),
                to_addr: format!("bot:{}", req.bot_slug),
                resolved_targets: vec![format!("bot:{}", req.bot_slug)],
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
                subject: format!(
                    "Worker {} {}",
                    dispatch.id,
                    if succeeded { "succeeded" } else { "failed" }
                ),
                body: stdout_prev
                    .clone()
                    .or_else(|| stderr_prev.clone())
                    .unwrap_or_else(|| format!("exit_code={code:?}")),
                payload_json: None,
            });
            dispatch.state = next_state;
            dispatch.liveness = LivenessVerdict::Exited;
            dispatch.liveness_reason = Some("process_exited".to_string());
            dispatch.exit_code = code;
            dispatch.stdout_preview = stdout_prev;
            dispatch.stderr_preview = stderr_prev;
            dispatch.finished_at = Some(fin_ts);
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
        let (out_path, err_path) = worker_log_paths(&self.home, &w.id);
        let stdout_prev = read_preview_file(&out_path);
        let stderr_prev = read_preview_file(&err_path);

        if w.state.is_active() {
            let (verdict, reason) = probe_pid_liveness(w.pid, false);
            match verdict {
                LivenessVerdict::Live => {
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
                    w.state = WorkerDispatchState::Running;
                    w.liveness = LivenessVerdict::Live;
                    w.liveness_reason = Some(reason);
                }
                LivenessVerdict::Exited => {
                    let fin = now_iso();
                    db.update_worker_dispatch_runtime(
                        &w.id,
                        WorkerDispatchState::Succeeded,
                        LivenessVerdict::Exited,
                        Some(&reason),
                        w.exit_code,
                        stdout_prev.as_deref(),
                        stderr_prev.as_deref(),
                        Some(&fin),
                    )?;
                    let _ = db.insert_agent_mail(&NewAgentMailInput {
                        run_id: Some(w.run_id.clone()),
                        task_id: Some(w.task_id.clone()),
                        dispatch_id: Some(w.id.clone()),
                        item_id: w.item_id,
                        thread_id: Some(format!("dispatch:{}", w.id)),
                        reply_to_id: None,
                        from_addr: format!("worker:{}", w.id),
                        to_addr: format!("bot:{}", w.bot_slug),
                        resolved_targets: vec![format!("bot:{}", w.bot_slug)],
                        kind: AgentMailKind::WorkerDone,
                        priority: MailPriority::Normal,
                        subject: format!("Worker {} exited", w.id),
                        body: stdout_prev
                            .clone()
                            .unwrap_or_else(|| "Process exited (verified via ESRCH).".to_string()),
                        payload_json: None,
                    });
                    w.state = WorkerDispatchState::Succeeded;
                    w.liveness = LivenessVerdict::Exited;
                    w.liveness_reason = Some(reason);
                    w.finished_at = Some(fin);
                }
                LivenessVerdict::Unverifiable => {
                    // Never transition to Exited or auto-respawn on Unverifiable!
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
                    w.liveness = LivenessVerdict::Unverifiable;
                    w.liveness_reason = Some(reason);
                }
            }
            if stdout_prev.is_some() {
                w.stdout_preview = stdout_prev;
            }
            if stderr_prev.is_some() {
                w.stderr_preview = stderr_prev;
            }
        }
        Ok(w)
    }

    pub fn orch_worker_stop(&self, dispatch_id: &str) -> Result<WorkerStopResult, BotsError> {
        let db = self.home.open_db()?;
        let mut w = db.get_worker_dispatch(dispatch_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("worker dispatch '{dispatch_id}' not found"))
        })?;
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
        let (before_verdict, _) = probe_pid_liveness(Some(pgid), false);
        let already_exited = before_verdict == LivenessVerdict::Exited;
        let mut signal_sent = false;
        if !already_exited {
            signal_process_group_esrch(pgid, "TERM")
                .map_err(|e| BotsError::InvalidArg(format!("SIGTERM failed: {e}")))?;
            signal_sent = true;
            for _ in 0..10 {
                let (v, _) = probe_pid_liveness(Some(pgid), false);
                if v == LivenessVerdict::Exited {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let (mid_v, _) = probe_pid_liveness(Some(pgid), false);
            if mid_v != LivenessVerdict::Exited {
                let _ = signal_process_group_esrch(pgid, "KILL");
                thread::sleep(Duration::from_millis(80));
            }
        }
        let (out_path, err_path) = worker_log_paths(&self.home, &w.id);
        let stdout_prev = read_preview_file(&out_path);
        let stderr_prev = read_preview_file(&err_path);
        let fin = now_iso();
        db.update_worker_dispatch_runtime(
            &w.id,
            WorkerDispatchState::Stopped,
            LivenessVerdict::Exited,
            Some("stopped_by_pgid_signal"),
            None,
            stdout_prev.as_deref(),
            stderr_prev.as_deref(),
            Some(&fin),
        )?;
        let _ = db.insert_agent_mail(&NewAgentMailInput {
            run_id: Some(w.run_id.clone()),
            task_id: Some(w.task_id.clone()),
            dispatch_id: Some(w.id.clone()),
            item_id: w.item_id,
            thread_id: Some(format!("dispatch:{}", w.id)),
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
        w.finished_at = Some(fin);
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
            if w.state.is_active() && self.orch_worker_status(&w.id).is_ok() {
                refreshed += 1;
            }
        }
        Ok(refreshed)
    }

    pub fn orch_mail_send(&self, req: &MailSendRequest) -> Result<AgentMail, BotsError> {
        let target =
            parse_mail_target(&req.to_addr).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let db = self.home.open_db()?;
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
        };

        let mail = db.insert_agent_mail(&NewAgentMailInput {
            run_id: req.run_id.clone(),
            task_id: req.task_id.clone(),
            dispatch_id: req.dispatch_id.clone(),
            item_id: req.item_id,
            thread_id: req.thread_id.clone(),
            reply_to_id: req.reply_to_id,
            from_addr: req.from_addr.trim().to_string(),
            to_addr: req.to_addr.trim().to_string(),
            resolved_targets,
            kind: req.kind,
            priority: req.priority,
            subject: redact_secrets(req.subject.trim()).text,
            body: redact_secrets(req.body.trim()).text,
            payload_json: req.payload_json.clone(),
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
                    force_spawn_fail_for_test: false,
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
                force_spawn_fail_for_test: false,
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
                force_spawn_fail_for_test: true,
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
            force_spawn_fail_for_test: false,
        });
        assert!(blocked.unwrap_err().to_string().contains("circuit breaker"));

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn pgid_stop_and_three_verdict_liveness_and_mail_kinds() {
        let (base, orch, wt) = temp_orch();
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
                force_spawn_fail_for_test: false,
            })
            .unwrap();
        assert_eq!(w.liveness, LivenessVerdict::Live);
        let live_check = orch.orch_worker_status(&w.id).unwrap();
        assert_eq!(live_check.liveness, LivenessVerdict::Live);

        let stopped = orch.orch_worker_stop(&w.id).unwrap();
        assert!(stopped.signal_sent);
        assert_eq!(stopped.dispatch.state, WorkerDispatchState::Stopped);
        assert_eq!(stopped.dispatch.liveness, LivenessVerdict::Exited);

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
                })
                .unwrap();
            assert_eq!(m.kind, kind);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
