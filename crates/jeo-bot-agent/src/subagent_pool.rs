//! Unified Bot -> Sub-Agent Pool coordinator (`planner | researcher | coder | verifier | browser_pc`).
//!
//! Guarantees:
//! - Enforces `MAX_CONCURRENT_SUBAGENTS_PER_BOT` (4) and `clamp_subagent_step_budget`.
//! - Issues short-lived Ed25519 root + attenuated `CapabilityToken` per sub-agent (`TTL <= 900s`,
//!   `lease_epoch` fenced, monotonic narrowing only).
//! - Isolates Tier 1 `subagent_ephemeral_traces` strictly to each `subagent_run_id` and returns
//!   ONLY redacted `summary_text` to the parent Bot.
//! - Provides cross-OS `SubagentWatchdog` timeout and child process-tree termination
//!   (`#[cfg(unix)]` process kill, `#[cfg(windows)]` `taskkill /T /F /PID`).

use jeo_bot_policy::{
    clamp_subagent_step_budget, redact_secrets, scrub_skill_doc_secrets, AttenuationRequest,
    CapabilitySigningKey, CapabilityToken, CapabilityTokenClaims, CapabilityVerifyingKey,
    SubagentRole, SubagentRunState, MAX_CAPABILITY_TOKEN_TTL_SECS,
    MAX_CONCURRENT_SUBAGENTS_PER_BOT,
};
use jeo_bot_store::{NewSubagentRun, StateDb, SubagentRunRecord};
use serde::{Deserialize, Serialize};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

type ParallelRunSlot = (usize, Result<SubagentRunRecord, String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentExecutionMode {
    Sequential,
    Parallel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentPlanStep {
    pub role: SubagentRole,
    pub objective: String,
    pub execution_target: String,
    pub allowed_actions: Vec<String>,
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub step_budget: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentStepOutcome {
    pub summary_text: String,
    pub steps_used: u32,
    #[serde(default)]
    pub traces: Vec<(i64, String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentTreeReport {
    pub parent_run_id: String,
    pub owner_bot_slug: String,
    pub mode: SubagentExecutionMode,
    pub runs: Vec<SubagentRunRecord>,
    pub combined_summary: String,
    pub all_succeeded: bool,
}

pub trait SubagentStepExecutor: Send + Sync {
    fn run_subagent(
        &self,
        run: &SubagentRunRecord,
        plan: &SubagentPlanStep,
        token: &CapabilityToken,
        verifying_key: &CapabilityVerifyingKey,
        prior_summaries: &[String],
    ) -> Result<SubagentStepOutcome, (String, String)>;
}

/// Cross-OS safe process-tree terminator for hung/timed-out sub-agent children.
pub struct SubagentWatchdog {
    pub timeout: Duration,
}

impl SubagentWatchdog {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout: timeout.max(Duration::from_millis(50)),
        }
    }

    pub fn terminate_pid_tree(pid: u32) {
        if pid == 0 {
            return;
        }
        #[cfg(unix)]
        {
            let _ = Command::new("/bin/kill")
                .args(["-TERM", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = Command::new("/bin/kill")
                .args(["-KILL", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(windows)]
        {
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    /// Wait on a spawned child process up to `self.timeout`; kill its tree on expiry.
    pub fn wait_or_kill(&self, child: &mut Child) -> Result<bool, String> {
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_status)) => return Ok(true),
                Ok(None) => {
                    if start.elapsed() >= self.timeout {
                        Self::terminate_pid_tree(child.id());
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(false);
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    Self::terminate_pid_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e.to_string());
                }
            }
        }
    }
}

pub struct SubagentPool {
    signing_key: CapabilitySigningKey,
    lease_epoch: u64,
    token_ttl_secs: u64,
    watchdog_timeout: Duration,
}

impl SubagentPool {
    pub fn new(
        signing_key: CapabilitySigningKey,
        lease_epoch: u64,
        token_ttl_secs: u64,
        watchdog_timeout: Duration,
    ) -> Self {
        Self {
            signing_key,
            lease_epoch: lease_epoch.max(1),
            token_ttl_secs: token_ttl_secs.clamp(1, MAX_CAPABILITY_TOKEN_TTL_SECS),
            watchdog_timeout: watchdog_timeout.max(Duration::from_millis(50)),
        }
    }

    pub fn verifying_key(&self) -> CapabilityVerifyingKey {
        self.signing_key.verifying_key()
    }

    /// Default specialist pipeline (`researcher -> coder -> verifier`).
    pub fn default_plan_for_prompt(
        prompt: &str,
        workspace_path: &str,
        step_budget: u32,
        requested_roles: Option<&[String]>,
    ) -> Vec<SubagentPlanStep> {
        let per_role_budget = clamp_subagent_step_budget(step_budget);
        let roles: Vec<SubagentRole> = match requested_roles {
            Some(list) if !list.is_empty() => list
                .iter()
                .filter_map(|r| r.parse::<SubagentRole>().ok())
                .take(MAX_CONCURRENT_SUBAGENTS_PER_BOT as usize)
                .collect(),
            _ => vec![
                SubagentRole::Researcher,
                SubagentRole::Coder,
                SubagentRole::Verifier,
            ],
        };
        let roles = if roles.is_empty() {
            vec![
                SubagentRole::Researcher,
                SubagentRole::Coder,
                SubagentRole::Verifier,
            ]
        } else {
            roles
        };
        let ws = if workspace_path.trim().is_empty() {
            ".".to_string()
        } else {
            workspace_path.trim().to_string()
        };
        let short_prompt: String = redact_secrets(prompt).text.chars().take(240).collect();
        roles
            .into_iter()
            .map(|role| {
                let (actions, target) = match role {
                    SubagentRole::Planner => (vec!["read", "search"], "local_worktree"),
                    SubagentRole::Researcher => (vec!["read", "find", "search"], "local_worktree"),
                    SubagentRole::Coder => (vec!["read", "search", "write"], "local_worktree"),
                    SubagentRole::Verifier => (vec!["read", "verify"], "local_sandbox"),
                    SubagentRole::BrowserPc => (vec!["browser_read"], "local_sandbox"),
                };
                SubagentPlanStep {
                    role,
                    objective: format!("[{}] {}", role.as_str(), short_prompt),
                    execution_target: target.to_string(),
                    allowed_actions: actions.into_iter().map(str::to_string).collect(),
                    allowed_paths: vec![ws.clone()],
                    step_budget: per_role_budget,
                }
            })
            .collect()
    }

    fn issue_attenuated_token(
        &self,
        owner_bot_slug: &str,
        subagent_run_id: &str,
        plan: &SubagentPlanStep,
    ) -> Result<CapabilityToken, String> {
        let now = unix_now_secs();
        let parent_actions = vec![
            "read".to_string(),
            "find".to_string(),
            "search".to_string(),
            "write".to_string(),
            "verify".to_string(),
            "browser_read".to_string(),
        ];
        let root_claims = CapabilityTokenClaims {
            owner_bot_slug: owner_bot_slug.to_string(),
            subagent_run_id: subagent_run_id.to_string(),
            role: plan.role,
            execution_target: plan.execution_target.clone(),
            allowed_actions: parent_actions,
            allowed_paths: plan.allowed_paths.clone(),
            lease_epoch: self.lease_epoch,
            issued_at: now,
            expires_at: now + self.token_ttl_secs,
            parent_token_sha256: None,
        };
        let root = CapabilityToken::issue(&self.signing_key, root_claims, now)
            .map_err(|e| e.to_string())?;
        let child_ttl = self.token_ttl_secs.min(600);
        root.attenuate(
            &self.signing_key,
            AttenuationRequest {
                allowed_actions: Some(plan.allowed_actions.clone()),
                allowed_paths: Some(plan.allowed_paths.clone()),
                expires_at: Some(now + child_ttl),
                ..Default::default()
            },
            now,
        )
        .map_err(|e| e.to_string())
    }

    fn run_one(
        &self,
        open_db: &(dyn Fn() -> Result<StateDb, String> + Sync),
        parent_run_id: &str,
        owner_bot_slug: &str,
        plan: &SubagentPlanStep,
        executor: &dyn SubagentStepExecutor,
        prior_summaries: &[String],
    ) -> Result<SubagentRunRecord, String> {
        let db = open_db()?;
        let sub_id = format!(
            "sub_{}",
            jeo_bot_store::random_hex(8).map_err(|e| e.to_string())?
        );
        let token = self.issue_attenuated_token(owner_bot_slug, &sub_id, plan)?;
        let token_hash = token.token_sha256();
        let vk = self.verifying_key();
        // Pre-verify attenuated token before even starting execution.
        token
            .verify(&vk, unix_now_secs(), self.lease_epoch)
            .map_err(|e| e.to_string())?;

        let created = db
            .create_subagent_run(&NewSubagentRun {
                id: Some(sub_id.clone()),
                parent_run_id: parent_run_id.to_string(),
                owner_bot_slug: owner_bot_slug.to_string(),
                role: plan.role,
                execution_target: plan.execution_target.clone(),
                capability_token_sha256: token_hash,
                lease_epoch: self.lease_epoch,
                step_budget: plan.step_budget,
            })
            .map_err(|e| e.to_string())?;

        let _ = db
            .transition_subagent_run_cas(
                &created.id,
                SubagentRunState::Queued,
                SubagentRunState::Running,
                self.lease_epoch,
                Some(0),
                None,
                None,
            )
            .map_err(|e| e.to_string())?;

        let _ = db.append_subagent_trace(
            &created.id,
            self.lease_epoch,
            0,
            "thought",
            &format!(
                "role={} target={} objective={}",
                plan.role.as_str(),
                plan.execution_target,
                plan.objective
            ),
        );

        let started = Instant::now();
        let result = executor.run_subagent(&created, plan, &token, &vk, prior_summaries);
        if started.elapsed() > self.watchdog_timeout {
            let err_msg = format!(
                "subagent '{}' exceeded watchdog timeout {:?}",
                created.id, self.watchdog_timeout
            );
            let _ = db.append_subagent_trace(
                &created.id,
                self.lease_epoch,
                1,
                "postcondition",
                &err_msg,
            );
            return db
                .transition_subagent_run_cas(
                    &created.id,
                    SubagentRunState::Running,
                    SubagentRunState::Killed,
                    self.lease_epoch,
                    Some(1),
                    Some(&err_msg),
                    Some("watchdog"),
                )
                .map_err(|e| e.to_string());
        }

        match result {
            Ok(out) => {
                for (step_idx, ev_kind, payload) in &out.traces {
                    let _ = db.append_subagent_trace(
                        &created.id,
                        self.lease_epoch,
                        *step_idx,
                        ev_kind,
                        payload,
                    );
                }
                let safe_summary = scrub_skill_doc_secrets(&out.summary_text);
                let safe_summary = redact_secrets(&safe_summary).text;
                let _ = db.append_subagent_trace(
                    &created.id,
                    self.lease_epoch,
                    (out.steps_used as i64).max(1),
                    "postcondition",
                    &safe_summary,
                );
                db.transition_subagent_run_cas(
                    &created.id,
                    SubagentRunState::Running,
                    SubagentRunState::Done,
                    self.lease_epoch,
                    Some(out.steps_used.max(1).min(created.step_budget)),
                    Some(&safe_summary),
                    None,
                )
                .map_err(|e| e.to_string())
            }
            Err((err_msg, err_kind)) => {
                let safe_err = redact_secrets(&scrub_skill_doc_secrets(&err_msg)).text;
                let _ = db.append_subagent_trace(
                    &created.id,
                    self.lease_epoch,
                    1,
                    "postcondition",
                    &format!("error ({err_kind}): {safe_err}"),
                );
                db.transition_subagent_run_cas(
                    &created.id,
                    SubagentRunState::Running,
                    SubagentRunState::Failed,
                    self.lease_epoch,
                    Some(1),
                    Some(&safe_err),
                    Some(&err_kind),
                )
                .map_err(|e| e.to_string())
            }
        }
    }

    /// Execute a bounded multi-role sub-agent tree sequentially or in parallel.
    /// Only redacted `summary_text` crosses back into `combined_summary`; raw Tier 1
    /// traces remain isolated inside `subagent_ephemeral_traces`.
    pub fn execute_tree<F>(
        &self,
        open_db: F,
        parent_run_id: &str,
        owner_bot_slug: &str,
        plans: &[SubagentPlanStep],
        mode: SubagentExecutionMode,
        executor: Arc<dyn SubagentStepExecutor>,
    ) -> Result<SubagentTreeReport, String>
    where
        F: Fn() -> Result<StateDb, String> + Send + Sync + 'static,
    {
        if plans.is_empty() {
            return Err("subagent plan cannot be empty".to_string());
        }
        let open_db = Arc::new(open_db);
        let mut runs = Vec::with_capacity(plans.len());
        let mut summaries = Vec::with_capacity(plans.len());

        match mode {
            SubagentExecutionMode::Sequential => {
                for plan in plans {
                    let rec = self.run_one(
                        &*open_db,
                        parent_run_id,
                        owner_bot_slug,
                        plan,
                        &*executor,
                        &summaries,
                    )?;
                    if let Some(ref s) = rec.summary_text {
                        summaries.push(format!("[{}] {}", rec.role, s));
                    }
                    let failed = rec.state != "done";
                    runs.push(rec);
                    if failed {
                        break;
                    }
                }
            }
            SubagentExecutionMode::Parallel => {
                let capped = &plans[..plans.len().min(MAX_CONCURRENT_SUBAGENTS_PER_BOT as usize)];
                let collected: Arc<Mutex<Vec<ParallelRunSlot>>> = Arc::new(Mutex::new(Vec::new()));
                thread::scope(|scope| {
                    for (idx, plan) in capped.iter().enumerate() {
                        let open_db_ref = Arc::clone(&open_db);
                        let exec_ref = Arc::clone(&executor);
                        let out_ref = Arc::clone(&collected);
                        scope.spawn(move || {
                            let res = self.run_one(
                                &*open_db_ref,
                                parent_run_id,
                                owner_bot_slug,
                                plan,
                                &*exec_ref,
                                &[],
                            );
                            let mut guard = out_ref.lock().unwrap_or_else(|e| e.into_inner());
                            guard.push((idx, res));
                        });
                    }
                });
                let mut rows = collected
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .drain(..)
                    .collect::<Vec<_>>();
                rows.sort_by_key(|(idx, _)| *idx);
                for (_, res) in rows {
                    let rec = res?;
                    if let Some(ref s) = rec.summary_text {
                        summaries.push(format!("[{}] {}", rec.role, s));
                    }
                    runs.push(rec);
                }
            }
        }

        let all_succeeded = !runs.is_empty() && runs.iter().all(|r| r.state == "done");
        let combined_summary = summaries.join("\n");
        Ok(SubagentTreeReport {
            parent_run_id: parent_run_id.to_string(),
            owner_bot_slug: owner_bot_slug.to_string(),
            mode,
            runs,
            combined_summary,
            all_succeeded,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DropKillChild(Option<Child>);
    impl Drop for DropKillChild {
        fn drop(&mut self) {
            if let Some(ref mut c) = self.0 {
                SubagentWatchdog::terminate_pid_tree(c.id());
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }

    struct MockExec;
    impl SubagentStepExecutor for MockExec {
        fn run_subagent(
            &self,
            run: &SubagentRunRecord,
            plan: &SubagentPlanStep,
            token: &CapabilityToken,
            vk: &CapabilityVerifyingKey,
            prior: &[String],
        ) -> Result<SubagentStepOutcome, (String, String)> {
            let first_action = plan
                .allowed_actions
                .first()
                .map(String::as_str)
                .unwrap_or("read");
            token
                .verify_action_and_path(
                    vk,
                    unix_now_secs(),
                    run.lease_epoch,
                    first_action,
                    plan.allowed_paths.first().map(String::as_str),
                )
                .map_err(|e| (e.to_string(), "policy".to_string()))?;
            Ok(SubagentStepOutcome {
                summary_text: format!("{} ok (prior={})", plan.role.as_str(), prior.len()),
                steps_used: 2,
                traces: vec![(1, "tool_call".into(), "raw-secret-trace-only".into())],
            })
        }
    }

    #[test]
    fn subagent_pool_executes_sequential_and_parallel_with_isolated_traces() {
        let dir = std::env::temp_dir().join(format!(
            "jeobts-subpool-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        let _ = StateDb::open(&db_path).unwrap();

        let sk = CapabilitySigningKey::from_seed([0x77u8; 32]);
        let pool = SubagentPool::new(sk, 1, 300, Duration::from_secs(5));
        let plans = SubagentPool::default_plan_for_prompt("Fix parser bug", ".", 8, None);
        assert_eq!(plans.len(), 3);

        let p_clone = db_path.clone();
        let report = pool
            .execute_tree(
                move || StateDb::open(&p_clone).map_err(|e| e.to_string()),
                "run_1",
                "coder",
                &plans,
                SubagentExecutionMode::Sequential,
                Arc::new(MockExec),
            )
            .unwrap();
        assert!(report.all_succeeded);
        assert_eq!(report.runs.len(), 3);
        assert!(!report.combined_summary.contains("raw-secret-trace-only"));

        let db = StateDb::open(&db_path).unwrap();
        let traces = db.list_subagent_traces(&report.runs[0].id, 10).unwrap();
        assert!(traces
            .iter()
            .any(|t| t.payload_redacted.contains("raw-secret-trace-only")));
        let other_traces = db.list_subagent_traces(&report.runs[1].id, 10).unwrap();
        assert!(other_traces
            .iter()
            .all(|t| t.subagent_run_id == report.runs[1].id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchdog_terminates_real_child_process_on_timeout() {
        #[cfg(unix)]
        let child = Command::new("/bin/sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        #[cfg(windows)]
        let child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        let mut guarded = DropKillChild(Some(child));
        let wd = SubagentWatchdog::new(Duration::from_millis(80));
        let finished = wd.wait_or_kill(guarded.0.as_mut().unwrap()).unwrap();
        assert!(!finished, "watchdog must terminate hung child process");
    }
}
