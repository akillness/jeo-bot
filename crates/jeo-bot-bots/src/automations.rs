//! In-daemon Wave 1 automation engine supporting:
//! - `Schedule`: 5-field cron or interval + scrubbed `--precheck` command
//! - `Event`: `--on '<source>.<event> [filters]'` + own-event loop guard
//! - `Wait`: `--once` with `--on` and/or `--by` (default `+7d`) single-fire idempotency
//! - Recipes: `watch-pr` and `watch-workflow` (`github.workflow_finished`)

use crate::{AskOptions, BotOrchestrator, BotsError, MailSendRequest};
use chrono::{DateTime, Utc};
use jeo_bot_policy::{
    build_minimal_subprocess_env, build_watch_pr_spec, build_watch_workflow_spec,
    clamp_precheck_timeout_secs, is_minute_bucket_fresh, matches_ingested_event,
    parse_event_trigger_spec, redact_secrets, resolve_wait_deadline, supported_trigger_options,
    CronExpr, DEFAULT_MAX_CONSECUTIVE_FAILURES, MIN_INTERVAL_MS,
};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::{
    AgentMailKind, AutomationKind, AutomationRule, AutomationRun, AutomationStatus, IngestedEvent,
    ItemState, MailPriority, TriggerOptionInfo,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PRECHECK_MAX_CAPTURE_BYTES: usize = 64 * 1024;
const PRECHECK_READER_TIMEOUT_GRACE: Duration = Duration::from_millis(150);

/// N3: bounded pipe reader backed by a shared buffer + condvar so a `setsid` descendant
/// keeping stdout/stderr open never stalls `run_precheck_command` on an unbounded `join()`.
struct BoundedPipeReader {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl BoundedPipeReader {
    fn spawn<R: Read + Send + 'static>(mut reader: R) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let buf_c = Arc::clone(&buf);
        let done_c = Arc::clone(&done);
        let _ = thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = buf_c.lock() {
                            if guard.len() < PRECHECK_MAX_CAPTURE_BYTES {
                                let rem = PRECHECK_MAX_CAPTURE_BYTES - guard.len();
                                let take = n.min(rem);
                                guard.extend_from_slice(&chunk[..take]);
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let (lock, cvar) = &*done_c;
            if let Ok(mut finished) = lock.lock() {
                *finished = true;
                cvar.notify_all();
            }
        });
        Self { buf, done }
    }

    fn is_finished(&self) -> bool {
        self.done.0.lock().is_ok_and(|g| *g)
    }

    fn wait_until(&self, deadline: Instant) -> bool {
        let (lock, cvar) = &*self.done;
        let Ok(mut finished) = lock.lock() else {
            return false;
        };
        while !*finished {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let wait_dur = deadline.saturating_duration_since(now);
            let Ok((next, timeout_res)) = cvar.wait_timeout(finished, wait_dur) else {
                return false;
            };
            finished = next;
            if timeout_res.timed_out() && !*finished {
                return false;
            }
        }
        true
    }

    fn snapshot(&self) -> Vec<u8> {
        self.buf.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
pub struct AutomationCreateRequest {
    pub bot_slug: String,
    pub name: String,
    pub prompt: String,
    pub cron_expr: Option<String>,
    pub every_ms: Option<u64>,
    pub precheck_cmd: Option<String>,
    pub precheck_timeout_secs: Option<u64>,
    pub on_spec: Option<String>,
    pub once: bool,
    pub by_iso: Option<String>,
    pub for_dur: Option<String>,
    pub item_id: Option<u64>,
    pub worktree_id: Option<String>,
    pub chat_target: Option<String>,
    pub results_to: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AutomationTickReport {
    pub evaluated: usize,
    pub fired: usize,
    pub skipped_precheck: usize,
    pub expired: usize,
    pub failed: usize,
    pub runs: Vec<AutomationRun>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventIngestReport {
    pub matched_count: usize,
    pub fired_count: usize,
    pub runs: Vec<AutomationRun>,
}

pub fn run_precheck_command(cmd: &str, timeout_secs: u64) -> (Option<i32>, String, bool) {
    run_precheck_command_with_home(None, cmd, timeout_secs)
}

/// Runs a minimally-env-scrubbed `--precheck` command with optional OS sandbox wrapping (H3),
/// concurrent pipe draining, bounded timeout, and POSIX process-group SIGTERM->SIGKILL cleanup (M4, M5).
pub fn run_precheck_command_with_home(
    home_root: Option<&std::path::Path>,
    cmd: &str,
    timeout_secs: u64,
) -> (Option<i32>, String, bool) {
    run_precheck_command_with_context(home_root, None, cmd, timeout_secs)
}

/// M-6: Runs an automation `--precheck` honoring Space/bot sandbox mode (fail-closed on DB/space error).
pub fn run_precheck_command_with_context(
    home_root: Option<&std::path::Path>,
    bot_slug: Option<&str>,
    cmd: &str,
    timeout_secs: u64,
) -> (Option<i32>, String, bool) {
    let base_env: BTreeMap<String, String> = std::env::vars().collect();
    let child_env = build_minimal_subprocess_env(&base_env);
    let mut _sb_temp_guard: Option<jeo_bot_store::SandboxTempDirGuard> = None;
    let resolved_home = home_root
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(jeo_bot_store::BotHome::resolve_default);
    let cwd_ws = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
    // L-2: Look up the bot's saved workspace so prechecks launched by a daemon from another cwd
    // still enforce the bot's own space sandbox policy (while prechecks execute in the process's current folder).
    let bot_ws: Option<std::path::PathBuf> = bot_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|slug| {
            jeo_bot_store::BotHome::new(resolved_home.clone())
                .load_bot(&slug.to_ascii_lowercase())
                .ok()
        })
        .and_then(|cfg| {
            let s = cfg.workspace.trim();
            let p = std::path::PathBuf::from(s);
            if !s.is_empty() && p.is_absolute() && std::fs::symlink_metadata(&p).is_ok() {
                Some(p)
            } else {
                None
            }
        });
    let mut check_paths: Vec<&std::path::Path> = Vec::with_capacity(2);
    if let Some(ref bw) = bot_ws {
        check_paths.push(bw.as_path());
    }
    check_paths.push(cwd_ws.as_path());
    let space_sb = match jeo_bot_store::resolve_sandbox_mode_for_workspace(
        &resolved_home,
        &check_paths,
        bot_slug,
        None,
    ) {
        Ok(m) => m,
        Err(e) => return (None, format!("precheck sandbox refused: {e}"), false),
    };
    let (sb_mode, sb_egress) = match jeo_bot_store::resolve_effective_sandbox_config(space_sb) {
        Ok(cfg) => cfg,
        Err(e) => return (None, format!("precheck refused: {e}"), false),
    };
    let ws = bot_ws.as_deref().unwrap_or(cwd_ws.as_path());
    let (prog, args, env_final) = if sb_mode != jeo_bot_types::SandboxMode::Off {
        match jeo_bot_store::prepare_sandboxed_command(
            sb_mode,
            sb_egress,
            ws,
            &resolved_home,
            &[],
            &[],
            "/bin/sh",
            &["-c".to_string(), cmd.to_string()],
            &child_env,
        ) {
            Ok(prep) => {
                _sb_temp_guard = Some(prep.temp_dir_guard);
                (prep.program, prep.args, prep.env)
            }
            Err(e) => return (None, format!("precheck sandbox refused: {e}"), false),
        }
    } else {
        (
            "/bin/sh".to_string(),
            vec!["-c".to_string(), cmd.to_string()],
            child_env,
        )
    };
    let mut command = Command::new(&prog);
    command
        .args(&args)
        .env_clear()
        .envs(&env_final)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = {
        #[cfg(feature = "test-loopback")]
        let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        match command.spawn() {
            Ok(c) => c,
            Err(e) => return (None, format!("precheck spawn error: {e}"), false),
        }
    };
    let pgid = child.id();
    let out_reader = child.stdout.take().map(BoundedPipeReader::spawn);
    let err_reader = child.stderr.take().map(BoundedPipeReader::spawn);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(1, 300));
    let mut timed_out = false;
    let mut exit_code: Option<i32> = None;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    #[cfg(unix)]
                    {
                        let _ = crate::signal_process_group_esrch(pgid, "TERM");
                        thread::sleep(Duration::from_millis(80));
                        let _ = crate::signal_process_group_esrch(pgid, "KILL");
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                #[cfg(unix)]
                {
                    let _ = crate::signal_process_group_esrch(pgid, "KILL");
                }
                let _ = child.kill();
                let _ = child.wait();
                let grace = Instant::now() + PRECHECK_READER_TIMEOUT_GRACE;
                if let Some(ref r) = out_reader {
                    let _ = r.wait_until(grace);
                }
                if let Some(ref r) = err_reader {
                    let _ = r.wait_until(grace);
                }
                return (None, e.to_string(), false);
            }
        }
    }

    // M5 + N3: even after the leader exited, wait up to remaining deadline for descendants holding
    // stdout/stderr open; kill the process group and use bounded grace so `setsid` never stalls.
    if !timed_out {
        let out_done = out_reader.as_ref().is_none_or(|r| r.wait_until(deadline));
        let err_done = err_reader.as_ref().is_none_or(|r| r.wait_until(deadline));
        let still_open = !out_done
            || !err_done
            || out_reader.as_ref().is_some_and(|r| !r.is_finished())
            || err_reader.as_ref().is_some_and(|r| !r.is_finished());
        if still_open {
            timed_out = true;
            #[cfg(unix)]
            {
                let _ = crate::signal_process_group_esrch(pgid, "TERM");
                thread::sleep(Duration::from_millis(80));
                let _ = crate::signal_process_group_esrch(pgid, "KILL");
            }
        }
    }

    let grace = Instant::now() + PRECHECK_READER_TIMEOUT_GRACE;
    if let Some(ref r) = out_reader {
        let _ = r.wait_until(grace);
    }
    if let Some(ref r) = err_reader {
        let _ = r.wait_until(grace);
    }
    if timed_out {
        return (None, "precheck timed out".to_string(), true);
    }
    let out_bytes = out_reader.map(|r| r.snapshot()).unwrap_or_default();
    let err_bytes = err_reader.map(|r| r.snapshot()).unwrap_or_default();
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out_bytes),
        String::from_utf8_lossy(&err_bytes)
    );
    (exit_code, redact_secrets(txt.trim()).text, false)
}

fn schedule_is_due(rule: &AutomationRule, now: DateTime<Utc>) -> bool {
    let now_ms = now.timestamp_millis().max(0) as u64;
    let last_ms = rule
        .last_run_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map_or(0, |d| d.timestamp_millis().max(0) as u64);

    if let Some(ref cron_raw) = rule.cron_expr {
        let Ok(expr) = CronExpr::parse(cron_raw) else {
            return false;
        };
        return expr.matches(now) && is_minute_bucket_fresh(now_ms, last_ms);
    }
    if let Some(every_ms) = rule.every_ms {
        if last_ms == 0 {
            return true;
        }
        return now_ms.saturating_sub(last_ms) >= every_ms.max(MIN_INTERVAL_MS);
    }
    false
}

/// Computes the next scheduled UTC RFC3339 timestamp for an active automation rule.
/// Returns `None` for paused/completed rules and pure event-triggered rules without a deadline.
pub fn compute_next_run_at(rule: &AutomationRule, now: DateTime<Utc>) -> Option<String> {
    if rule.status != AutomationStatus::Active {
        return None;
    }
    if rule.kind == AutomationKind::Wait || rule.once {
        return rule.deadline_at.clone();
    }
    if let Some(ref cron_raw) = rule.cron_expr {
        let expr = CronExpr::parse(cron_raw).ok()?;
        let now_ms = now.timestamp_millis().max(0) as u64;
        let last_dt = rule
            .last_run_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));
        let last_ms = last_dt.map_or(0, |d| d.timestamp_millis().max(0) as u64);
        let cursor = if is_minute_bucket_fresh(now_ms, last_ms) {
            now
        } else {
            let base = last_dt.map_or(now, |l| l.max(now));
            base + chrono::Duration::minutes(1)
        };
        return expr
            .next_after(cursor)
            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    }
    if let Some(every_ms) = rule.every_ms {
        let step = every_ms.max(MIN_INTERVAL_MS) as i64;
        let next = match rule
            .last_run_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
        {
            Some(last) => (last + chrono::Duration::milliseconds(step)).max(now),
            None => now,
        };
        return Some(next.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    }
    None
}

pub fn compute_next_run_at_now(rule: &AutomationRule) -> Option<String> {
    compute_next_run_at(rule, Utc::now())
}

impl BotOrchestrator {
    pub fn automation_create(
        &self,
        req: &AutomationCreateRequest,
    ) -> Result<AutomationRule, BotsError> {
        if req.name.trim().is_empty() {
            return Err(BotsError::InvalidArg(
                "automation name must not be empty".into(),
            ));
        }
        if req.prompt.trim().is_empty() {
            return Err(BotsError::InvalidArg(
                "automation prompt must not be empty".into(),
            ));
        }
        let now = Utc::now();
        let event_trigger = req
            .on_spec
            .as_deref()
            .map(parse_event_trigger_spec)
            .transpose()
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let has_schedule = req.cron_expr.is_some() || req.every_ms.is_some();
        let has_on = event_trigger.is_some();
        if let Some(ref expr) = req.cron_expr {
            CronExpr::parse(expr).map_err(|e| BotsError::Cron(e.to_string()))?;
        }
        if let Some(ms) = req.every_ms {
            if ms < MIN_INTERVAL_MS {
                return Err(BotsError::InvalidArg(format!(
                    "interval must be >= {MIN_INTERVAL_MS} ms"
                )));
            }
        }

        // M7: reject contradictory or un-fireable rule combinations.
        let has_deadline_arg = req.by_iso.is_some() || req.for_dur.is_some();
        if req.once && has_schedule {
            return Err(BotsError::InvalidArg(
                "cannot combine --once with --cron/--every-ms; use --on and/or --by/--for".into(),
            ));
        }
        if has_on && has_schedule {
            return Err(BotsError::InvalidArg(
                "cannot combine --on with --cron/--every-ms; create separate event and schedule rules".into(),
            ));
        }
        if has_schedule && has_deadline_arg {
            return Err(BotsError::InvalidArg(
                "cannot combine --cron/--every-ms with --by/--for".into(),
            ));
        }
        if req.once && !has_on && !has_deadline_arg {
            return Err(BotsError::InvalidArg(
                "bare --once requires --on and/or --by/--for".into(),
            ));
        }

        let is_wait = req.once || (!has_schedule && has_deadline_arg);
        let kind = if is_wait {
            AutomationKind::Wait
        } else if has_on {
            AutomationKind::Event
        } else if has_schedule {
            AutomationKind::Schedule
        } else {
            return Err(BotsError::InvalidArg(
                "specify --cron/--every-ms, --on, or --once --by/--for".into(),
            ));
        };

        let deadline_at = if is_wait {
            resolve_wait_deadline(now, has_on, req.by_iso.as_deref(), req.for_dur.as_deref())
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
        } else {
            None
        };

        let chat_target = match req.chat_target.as_deref() {
            Some(v) => jeo_bot_policy::validate_chat_target(v).map_err(BotsError::InvalidArg)?,
            None => "home_chat".to_string(),
        };
        let results_to = match req.results_to.as_deref() {
            Some(v) => jeo_bot_policy::validate_results_to(v).map_err(BotsError::InvalidArg)?,
            None => "chat".to_string(),
        };
        // R2-L8: Refuse results_to='item' unless linked to an existing item.
        if results_to == "item" {
            let Some(item_id) = req.item_id else {
                return Err(BotsError::InvalidArg(
                    "results_to='item' requires --item <id>".into(),
                ));
            };
            let db_check = self.home.open_db()?;
            if db_check.get_item(item_id)?.is_none() {
                return Err(BotsError::InvalidArg(format!(
                    "results_to='item' references nonexistent item #{item_id}"
                )));
            }
        }
        let ts = now_iso();
        let id = format!("auto_{}", &random_hex(6)?);
        let rule = AutomationRule {
            id: id.clone(),
            bot_slug: req.bot_slug.trim().to_string(),
            name: req.name.trim().to_string(),
            kind,
            status: AutomationStatus::Active,
            cron_expr: req.cron_expr.clone(),
            every_ms: req.every_ms,
            precheck_cmd: req.precheck_cmd.clone(),
            precheck_timeout_secs: clamp_precheck_timeout_secs(req.precheck_timeout_secs),
            event_trigger,
            once: is_wait,
            deadline_at,
            prompt: req.prompt.trim().to_string(),
            item_id: req.item_id,
            worktree_id: req.worktree_id.clone(),
            chat_target,
            results_to,
            last_run_at: None,
            run_count: 0,
            consecutive_failures: 0,
            max_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            pause_reason: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_automation(&rule)?;
        if let Some(item_id) = rule.item_id {
            let _ = db.add_item_link(
                item_id,
                "automation",
                &id,
                Some(&rule.name),
                "open",
                &format!("bot:{}", rule.bot_slug),
            );
        }
        Ok(rule)
    }

    pub fn automation_list(
        &self,
        bot_slug: Option<&str>,
        kind: Option<AutomationKind>,
    ) -> Result<Vec<AutomationRule>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_automations(bot_slug, kind)?)
    }

    pub fn automation_show(
        &self,
        id: &str,
    ) -> Result<(AutomationRule, Vec<AutomationRun>), BotsError> {
        let db = self.home.open_db()?;
        let rule = db
            .get_automation(id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("automation '{id}' not found")))?;
        let runs = db.list_automation_runs(id, 50)?;
        Ok((rule, runs))
    }

    pub fn automation_pause(
        &self,
        id: &str,
        reason: Option<&str>,
    ) -> Result<AutomationRule, BotsError> {
        let db = self.home.open_db()?;
        db.set_automation_status(
            id,
            AutomationStatus::Paused,
            Some(reason.unwrap_or("manual")),
        )?
        .ok_or_else(|| BotsError::InvalidArg(format!("automation '{id}' not found")))
    }

    pub fn automation_resume(&self, id: &str) -> Result<AutomationRule, BotsError> {
        let db = self.home.open_db()?;
        db.set_automation_status(id, AutomationStatus::Active, None)?
            .ok_or_else(|| BotsError::InvalidArg(format!("automation '{id}' not found")))
    }

    pub fn automation_remove(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.remove_automation(id)?)
    }

    pub fn automation_trigger_options(&self) -> Vec<TriggerOptionInfo> {
        supported_trigger_options()
    }

    pub fn automation_watch_pr(
        &self,
        bot_slug: &str,
        pr_ref: &str,
        for_dur: Option<&str>,
        by_iso: Option<&str>,
        item_id: Option<u64>,
        prompt: Option<&str>,
    ) -> Result<AutomationRule, BotsError> {
        let now = Utc::now();
        let (spec, deadline, normalized) = build_watch_pr_spec(pr_ref, now, for_dur, by_iso)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let ts = now_iso();
        let id = format!("auto_{}", &random_hex(6)?);
        let default_prompt =
            format!("Check PR {normalized} updates (or re-read fresh via gh if deadline reached).");
        let rule = AutomationRule {
            id: id.clone(),
            bot_slug: bot_slug.trim().to_string(),
            name: format!("watch-pr {normalized}"),
            kind: AutomationKind::Wait,
            status: AutomationStatus::Active,
            cron_expr: None,
            every_ms: None,
            precheck_cmd: None,
            precheck_timeout_secs: 60,
            event_trigger: Some(spec),
            once: true,
            deadline_at: Some(deadline),
            prompt: prompt.unwrap_or(&default_prompt).to_string(),
            item_id,
            worktree_id: None,
            chat_target: "home_chat".to_string(),
            results_to: "chat".to_string(),
            last_run_at: None,
            run_count: 0,
            consecutive_failures: 0,
            max_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            pause_reason: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_automation(&rule)?;
        if let Some(iid) = item_id {
            let _ = db.add_item_link(
                iid,
                "pr",
                &normalized,
                None,
                "open",
                &format!("bot:{bot_slug}"),
            );
            let _ = db.add_item_link(
                iid,
                "automation",
                &id,
                Some(&rule.name),
                "open",
                &format!("bot:{bot_slug}"),
            );
        }
        Ok(rule)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn automation_watch_workflow(
        &self,
        bot_slug: &str,
        run_url: &str,
        repo_id: Option<&str>,
        contains: Option<&str>,
        by_iso: Option<&str>,
        item_id: Option<u64>,
        prompt: Option<&str>,
    ) -> Result<AutomationRule, BotsError> {
        let now = Utc::now();
        let (spec, deadline) = build_watch_workflow_spec(run_url, repo_id, contains, now, by_iso)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let ts = now_iso();
        let id = format!("auto_{}", &random_hex(6)?);
        let default_prompt = format!("Workflow finished: {run_url}");
        let rule = AutomationRule {
            id: id.clone(),
            bot_slug: bot_slug.trim().to_string(),
            name: format!(
                "watch-workflow {}",
                run_url.chars().take(48).collect::<String>()
            ),
            kind: AutomationKind::Wait,
            status: AutomationStatus::Active,
            cron_expr: None,
            every_ms: None,
            precheck_cmd: None,
            precheck_timeout_secs: 60,
            event_trigger: Some(spec),
            once: true,
            deadline_at: Some(deadline),
            prompt: prompt.unwrap_or(&default_prompt).to_string(),
            item_id,
            worktree_id: None,
            chat_target: "home_chat".to_string(),
            results_to: "chat".to_string(),
            last_run_at: None,
            run_count: 0,
            consecutive_failures: 0,
            max_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            pause_reason: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_automation(&rule)?;
        if let Some(iid) = item_id {
            let _ = db.add_item_link(
                iid,
                "automation",
                &id,
                Some(&rule.name),
                "open",
                &format!("bot:{bot_slug}"),
            );
        }
        Ok(rule)
    }

    fn execute_automation_prompt(
        &self,
        rule: &AutomationRule,
        ask_opts: &AskOptions,
        trigger_detail: &str,
    ) -> (bool, Option<String>, Option<String>) {
        // C1: an unregistered target bot MUST fail (never fabricate success).
        if self.home.load_bot(&rule.bot_slug).is_err() {
            return (
                false,
                None,
                Some(format!("bot '{}' is not registered", rule.bot_slug)),
            );
        }
        if ask_opts.dry_run {
            return (
                true,
                Some(format!(
                    "[dry-run] automation '{}' ({trigger_detail}) would run for @{} (chat_target={}, results_to={}): {}",
                    rule.name, rule.bot_slug, rule.chat_target, rule.results_to, rule.prompt
                )),
                None,
            );
        }
        // L9: Resolve target bot chat per `rule.chat_target` (`home_chat|new_chat|thread`).
        let target_chat_id = match rule.chat_target.as_str() {
            "new_chat" => self
                .bot_chats_create(
                    &rule.bot_slug,
                    jeo_bot_types::BotChatKind::Job,
                    Some(&format!("automation:{} ({trigger_detail})", rule.name)),
                    None,
                )
                .ok()
                .map(|c| c.id),
            "thread" => {
                let thread_title = format!("automation:{}", rule.id);
                let existing = self
                    .bot_chats_list(Some(&rule.bot_slug), false)
                    .ok()
                    .and_then(|list| {
                        list.into_iter().find(|c| {
                            c.kind == jeo_bot_types::BotChatKind::Thread && c.title == thread_title
                        })
                    });
                existing.map(|c| c.id).or_else(|| {
                    self.bot_chats_create(
                        &rule.bot_slug,
                        jeo_bot_types::BotChatKind::Thread,
                        Some(&thread_title),
                        None,
                    )
                    .ok()
                    .map(|c| c.id)
                })
            }
            _ => {
                let existing = self
                    .bot_chats_list(Some(&rule.bot_slug), false)
                    .ok()
                    .and_then(|list| {
                        list.into_iter()
                            .find(|c| c.kind == jeo_bot_types::BotChatKind::Home)
                    });
                existing.map(|c| c.id).or_else(|| {
                    self.bot_chats_new_home(&rule.bot_slug, None)
                        .ok()
                        .map(|r| r.chat.id)
                })
            }
        };
        match self.ask(&rule.bot_slug, &rule.prompt, ask_opts) {
            Ok(resp) => {
                let clean_snippet: String =
                    redact_secrets(&resp.text).text.chars().take(400).collect();
                // L9: Route automation result per `rule.results_to` (`chat|slack|item|webhook`).
                match rule.results_to.as_str() {
                    "item" => {
                        if let Some(item_id) = rule.item_id {
                            if let Ok(db) = self.home.open_db() {
                                let _ = db.append_item_event(
                                    item_id,
                                    "automation_result",
                                    "system:automation",
                                    &format!("Automation '{}' result: {clean_snippet}", rule.name),
                                    None,
                                );
                            }
                        }
                    }
                    dest @ ("chat" | "slack" | "webhook") => {
                        let delivery_mode = if dest == "chat" {
                            "chat"
                        } else {
                            "internal_bot_mail"
                        };
                        let external_delivered = false;
                        let subject = if dest == "chat" {
                            format!("[Automation -> chat] {}", rule.name)
                        } else {
                            format!("[Automation -> internal_bot_mail ({dest})] {}", rule.name)
                        };
                        if let Ok(db) = self.home.open_db() {
                            let _ = db.insert_agent_mail(&jeo_bot_store::NewAgentMailInput {
                                run_id: None,
                                task_id: None,
                                dispatch_id: None,
                                item_id: rule.item_id,
                                chat_id: target_chat_id.clone(),
                                thread_id: Some(format!("automation:{}", rule.id)),
                                reply_to_id: None,
                                from_addr: "system:automation".to_string(),
                                to_addr: format!("bot:{}", rule.bot_slug),
                                resolved_targets: vec![rule.bot_slug.clone()],
                                kind: AgentMailKind::Status,
                                priority: MailPriority::Normal,
                                subject,
                                body: clean_snippet.clone(),
                                payload_json: Some(
                                    serde_json::json!({
                                        "automation_id": rule.id,
                                        "chat_target": rule.chat_target,
                                        "results_to": dest,
                                        "requested_results_to": dest,
                                        "delivery_mode": delivery_mode,
                                        "external_delivered": external_delivered,
                                        "target_chat_id": target_chat_id,
                                    })
                                    .to_string(),
                                ),
                            });
                        }
                    }
                    _ => {}
                }
                if let Ok(db) = self.home.open_db() {
                    let delivery_mode = match rule.results_to.as_str() {
                        "slack" | "webhook" => "internal_bot_mail",
                        other => other,
                    };
                    let _ = db.append_activity_log(&jeo_bot_store::NewActivityEvent {
                        space_slug: Some("main".to_string()),
                        bot_slug: Some(rule.bot_slug.clone()),
                        actor: "system:automation".to_string(),
                        category: "automation".to_string(),
                        action: "route_result".to_string(),
                        provenance_tier: "system_internal".to_string(),
                        safety_verdict: "allow".to_string(),
                        summary: format!(
                            "automation={} chat_target={} results_to={} delivery_mode={delivery_mode} chat_id={}",
                            rule.id,
                            rule.chat_target,
                            rule.results_to,
                            target_chat_id.as_deref().unwrap_or("-")
                        ),
                        receipt_hash: None,
                    });
                }
                (true, Some(resp.text), None)
            }
            Err(e) => (false, None, Some(redact_secrets(&e.to_string()).text)),
        }
    }

    fn wake_linked_item_after_wait(&self, rule: &AutomationRule, ending: &str) {
        if let Some(item_id) = rule.item_id {
            if let Ok(db) = self.home.open_db() {
                let _ = db.append_item_event(
                    item_id,
                    "wait_ended",
                    "system:automation",
                    &format!("Wait '{}' ended ({ending})", rule.name),
                    None,
                );
                if let Ok(Some(item)) = db.get_item(item_id) {
                    if item.status == ItemState::Waiting {
                        let _ = db.update_item_atomic(
                            item_id,
                            None,
                            Some(ItemState::Working),
                            None,
                            None,
                            None,
                            Some(&format!("Resumed after wait {ending}")),
                            "system:automation",
                            None,
                        );
                    }
                }
            }
            let _ = self.orch_mail_send(&MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: None,
                item_id: Some(item_id),
                thread_id: Some(format!("item:{item_id}")),
                reply_to_id: None,
                from_addr: "system:automation".to_string(),
                to_addr: format!("bot:{}", rule.bot_slug),
                kind: AgentMailKind::Status,
                priority: MailPriority::Normal,
                subject: format!("Wait ended ({ending}): {}", rule.name),
                body: rule.prompt.clone(),
                payload_json: None,
                chat: None,
            });
        }
    }

    pub fn automation_tick(
        &self,
        ask_opts: &AskOptions,
        at: Option<DateTime<Utc>>,
    ) -> Result<AutomationTickReport, BotsError> {
        let now = at.unwrap_or_else(Utc::now);
        let claim_ts = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let db = self.home.open_db()?;
        let rules = db.list_automations(None, None)?;
        drop(db);

        let mut report = AutomationTickReport::default();
        for rule in rules {
            if rule.status != AutomationStatus::Active {
                continue;
            }
            report.evaluated += 1;
            match rule.kind {
                AutomationKind::Schedule => {
                    if !schedule_is_due(&rule, now) {
                        continue;
                    }
                    // M6: atomically claim due schedule bucket before running in live mode.
                    // C1: dry-run ticks MUST be strictly non-mutating.
                    if !ask_opts.dry_run {
                        let db = self.home.open_db()?;
                        let claimed = db.try_claim_schedule_automation(
                            &rule.id,
                            rule.last_run_at.as_deref(),
                            &claim_ts,
                        )?;
                        drop(db);
                        if !claimed {
                            continue;
                        }
                    }
                    // N9: skip external prechecks during dry-run ticks so serve --dry-run is side-effect-free.
                    if !ask_opts.dry_run {
                        if let Some(ref precheck) = rule.precheck_cmd {
                            let (exit_code, msg, timed_out) = run_precheck_command_with_context(
                                Some(&self.home.root),
                                Some(&rule.bot_slug),
                                precheck,
                                rule.precheck_timeout_secs,
                            );
                            if exit_code != Some(0) {
                                let ts = now_iso();
                                let run = AutomationRun {
                                    id: format!("arun_{}", &random_hex(6)?),
                                    automation_id: rule.id.clone(),
                                    bot_slug: rule.bot_slug.clone(),
                                    trigger_kind: "schedule".to_string(),
                                    status: "skipped_precheck".to_string(),
                                    precheck_exit_code: exit_code,
                                    event_id: None,
                                    output: (!msg.is_empty()).then_some(msg),
                                    error: timed_out.then(|| "precheck_timeout".to_string()),
                                    started_at: ts.clone(),
                                    finished_at: Some(ts),
                                };
                                let db = self.home.open_db()?;
                                db.record_automation_run(&run, false, false)?;
                                report.skipped_precheck += 1;
                                report.runs.push(run);
                                continue;
                            }
                        }
                    }
                    let started = now_iso();
                    let (ok, out, err) =
                        self.execute_automation_prompt(&rule, ask_opts, "schedule");
                    let finished = now_iso();
                    let run = AutomationRun {
                        id: format!("arun_{}", &random_hex(6)?),
                        automation_id: rule.id.clone(),
                        bot_slug: rule.bot_slug.clone(),
                        trigger_kind: "schedule".to_string(),
                        status: if ok { "succeeded" } else { "failed" }.to_string(),
                        precheck_exit_code: rule.precheck_cmd.as_ref().map(|_| 0),
                        event_id: None,
                        output: out,
                        error: err,
                        started_at: started,
                        finished_at: Some(finished),
                    };
                    if !ask_opts.dry_run {
                        let db = self.home.open_db()?;
                        db.record_automation_run(&run, true, !ok)?;
                    }
                    if ok {
                        report.fired += 1;
                    } else {
                        report.failed += 1;
                    }
                    report.runs.push(run);
                }
                AutomationKind::Wait => {
                    let Some(ref dl_raw) = rule.deadline_at else {
                        continue;
                    };
                    let Ok(dl) = DateTime::parse_from_rfc3339(dl_raw) else {
                        continue;
                    };
                    if now < dl.with_timezone(&Utc) {
                        continue;
                    }
                    // M8 + N9: check precheck before claiming/expiring Wait rules, skipping in dry-run.
                    if !ask_opts.dry_run {
                        if let Some(ref precheck) = rule.precheck_cmd {
                            let (exit_code, msg, timed_out) = run_precheck_command_with_context(
                                Some(&self.home.root),
                                Some(&rule.bot_slug),
                                precheck,
                                rule.precheck_timeout_secs,
                            );
                            if exit_code != Some(0) {
                                let ts = now_iso();
                                let run = AutomationRun {
                                    id: format!("arun_{}", &random_hex(6)?),
                                    automation_id: rule.id.clone(),
                                    bot_slug: rule.bot_slug.clone(),
                                    trigger_kind: "deadline".to_string(),
                                    status: "skipped_precheck".to_string(),
                                    precheck_exit_code: exit_code,
                                    event_id: None,
                                    output: (!msg.is_empty()).then_some(msg),
                                    error: timed_out.then(|| "precheck_timeout".to_string()),
                                    started_at: ts.clone(),
                                    finished_at: Some(ts),
                                };
                                let db = self.home.open_db()?;
                                db.record_automation_run(&run, false, false)?;
                                report.skipped_precheck += 1;
                                report.runs.push(run);
                                continue;
                            }
                        }
                    }
                    if !ask_opts.dry_run {
                        let db = self.home.open_db()?;
                        let claimed = db.try_claim_once_automation(
                            &rule.id,
                            AutomationStatus::Expired,
                            "deadline_reached",
                        )?;
                        drop(db);
                        if !claimed {
                            continue;
                        }
                    }
                    let started = now_iso();
                    let (ok, out, err) =
                        self.execute_automation_prompt(&rule, ask_opts, "deadline");
                    let finished = now_iso();
                    let run = AutomationRun {
                        id: format!("arun_{}", &random_hex(6)?),
                        automation_id: rule.id.clone(),
                        bot_slug: rule.bot_slug.clone(),
                        trigger_kind: "deadline".to_string(),
                        status: if ok { "expired_fired" } else { "failed" }.to_string(),
                        precheck_exit_code: rule.precheck_cmd.as_ref().map(|_| 0),
                        event_id: None,
                        output: out,
                        error: err,
                        started_at: started,
                        finished_at: Some(finished),
                    };
                    if !ask_opts.dry_run {
                        let db = self.home.open_db()?;
                        db.record_automation_run(&run, true, !ok)?;
                        drop(db);
                        self.wake_linked_item_after_wait(&rule, "deadline");
                    }
                    if ok {
                        report.expired += 1;
                    } else {
                        report.failed += 1;
                    }
                    report.runs.push(run);
                }
                AutomationKind::Event => {}
            }
        }
        Ok(report)
    }

    pub fn automation_ingest_event(
        &self,
        event: &IngestedEvent,
        ask_opts: &AskOptions,
    ) -> Result<EventIngestReport, BotsError> {
        let db = self.home.open_db()?;
        let rules = db.list_automations(None, None)?;
        drop(db);

        let mut report = EventIngestReport::default();
        for rule in rules {
            if rule.status != AutomationStatus::Active {
                continue;
            }
            let Some(ref spec) = rule.event_trigger else {
                continue;
            };
            if !matches_ingested_event(spec, event) {
                continue;
            }
            // L2: deduplicate replayed event_id per rule before matching/firing.
            if let Some(ev_id) = event.event_id.as_deref().filter(|s| !s.trim().is_empty()) {
                let db = self.home.open_db()?;
                let seen = db.has_automation_seen_event(&rule.id, ev_id)?;
                drop(db);
                if seen {
                    continue;
                }
            }
            report.matched_count += 1;
            let trigger_detail = format!("{}.{}", event.source, event.event);

            // M8 + N9: run --precheck consistently on Event/Wait rules, skipping in dry-run.
            if !ask_opts.dry_run {
                if let Some(ref precheck) = rule.precheck_cmd {
                    let (exit_code, msg, timed_out) = run_precheck_command_with_context(
                        Some(&self.home.root),
                        Some(&rule.bot_slug),
                        precheck,
                        rule.precheck_timeout_secs,
                    );
                    if exit_code != Some(0) {
                        let ts = now_iso();
                        let run = AutomationRun {
                            id: format!("arun_{}", &random_hex(6)?),
                            automation_id: rule.id.clone(),
                            bot_slug: rule.bot_slug.clone(),
                            trigger_kind: trigger_detail,
                            status: "skipped_precheck".to_string(),
                            precheck_exit_code: exit_code,
                            event_id: event.event_id.clone(),
                            output: (!msg.is_empty()).then_some(msg),
                            error: timed_out.then(|| "precheck_timeout".to_string()),
                            started_at: ts.clone(),
                            finished_at: Some(ts),
                        };
                        let db = self.home.open_db()?;
                        let _ = db.try_reserve_automation_event_run(&run);
                        report.runs.push(run);
                        continue;
                    }
                }
            }

            // C1: dry-run ingest MUST NOT claim once-waits, mutate DB, or wake items.
            if ask_opts.dry_run {
                let started = now_iso();
                let (ok, out, err) =
                    self.execute_automation_prompt(&rule, ask_opts, &trigger_detail);
                let finished = now_iso();
                let run = AutomationRun {
                    id: format!("arun_{}", &random_hex(6)?),
                    automation_id: rule.id.clone(),
                    bot_slug: rule.bot_slug.clone(),
                    trigger_kind: trigger_detail,
                    status: if ok { "succeeded" } else { "failed" }.to_string(),
                    precheck_exit_code: rule.precheck_cmd.as_ref().map(|_| 0),
                    event_id: event.event_id.clone(),
                    output: out,
                    error: err,
                    started_at: started,
                    finished_at: Some(finished),
                };
                if ok {
                    report.fired_count += 1;
                }
                report.runs.push(run);
                continue;
            }

            // N6: claim `--once` rules BEFORE inserting any `automation_runs` placeholder row
            // so racing distinct events leave zero rows stuck in `running`.
            if rule.once {
                let db = self.home.open_db()?;
                let claimed = db.try_claim_once_automation(
                    &rule.id,
                    AutomationStatus::Completed,
                    "event_fired_once",
                )?;
                drop(db);
                if !claimed {
                    continue;
                }
            }

            // L2: reserve `(automation_id, event_id)` atomically when present.
            let run_id = format!("arun_{}", &random_hex(6)?);
            let started = now_iso();
            let mut reserved_ev = false;
            if event
                .event_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                let placeholder = AutomationRun {
                    id: run_id.clone(),
                    automation_id: rule.id.clone(),
                    bot_slug: rule.bot_slug.clone(),
                    trigger_kind: trigger_detail.clone(),
                    status: "running".to_string(),
                    precheck_exit_code: rule.precheck_cmd.as_ref().map(|_| 0),
                    event_id: event.event_id.clone(),
                    output: None,
                    error: None,
                    started_at: started.clone(),
                    finished_at: None,
                };
                let db = self.home.open_db()?;
                let inserted = db.try_reserve_automation_event_run(&placeholder)?;
                drop(db);
                if !inserted {
                    continue;
                }
                reserved_ev = true;
            }

            let (ok, out, err) = self.execute_automation_prompt(&rule, ask_opts, &trigger_detail);
            let finished = now_iso();
            let run = AutomationRun {
                id: run_id,
                automation_id: rule.id.clone(),
                bot_slug: rule.bot_slug.clone(),
                trigger_kind: trigger_detail,
                status: if ok { "succeeded" } else { "failed" }.to_string(),
                precheck_exit_code: rule.precheck_cmd.as_ref().map(|_| 0),
                event_id: event.event_id.clone(),
                output: out,
                error: err,
                started_at: started,
                finished_at: Some(finished),
            };
            let db = self.home.open_db()?;
            if reserved_ev {
                db.finalize_reserved_automation_run(&run, true, !ok)?;
            } else {
                db.record_automation_run(&run, true, !ok)?;
            }
            drop(db);
            if rule.once {
                self.wake_linked_item_after_wait(&rule, "event");
            }
            if ok {
                report.fired_count += 1;
            }
            report.runs.push(run);
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use jeo_bot_store::BotHome;
    use serde_json::json;
    use std::fs;

    #[test]
    fn precheck_pass_skip_event_loop_guard_and_once_idempotency() {
        let base = std::env::temp_dir().join(format!(
            "jeo-auto-rt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home_dir = base.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(home_dir));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        orch.create_bot(crate::CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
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
        let mut mock = BTreeMap::new();
        mock.insert("alpha".into(), "ok".into());
        let live = AskOptions {
            dry_run: false,
            provider: Some(jeo_bot_ai::ProviderKind::Mock),
            mock_replies: mock,
            ..Default::default()
        };
        let dry = AskOptions {
            dry_run: true,
            ..Default::default()
        };

        // Precheck skip (exit 1)
        let skipped_rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "skip-rule".into(),
                prompt: "should skip".into(),
                cron_expr: None,
                every_ms: Some(1_000),
                precheck_cmd: Some("exit 1".into()),
                precheck_timeout_secs: Some(5),
                on_spec: None,
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        let pass_rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "pass-rule".into(),
                prompt: "should run".into(),
                cron_expr: None,
                every_ms: Some(1_000),
                precheck_cmd: Some("exit 0".into()),
                precheck_timeout_secs: Some(5),
                on_spec: None,
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        // C1 + N9: dry-run tick must NOT record runs, consume rules, or execute prechecks
        let dry_rep = orch.automation_tick(&dry, None).unwrap();
        assert_eq!(dry_rep.skipped_precheck, 0);
        assert_eq!(dry_rep.fired, 2);
        assert!(orch.automation_show(&skipped_rule.id).unwrap().1.is_empty());
        assert!(orch.automation_show(&pass_rule.id).unwrap().1.is_empty());

        let rep = orch.automation_tick(&live, None).unwrap();
        assert_eq!(rep.skipped_precheck, 1);
        assert_eq!(rep.fired, 1);
        assert_eq!(
            orch.automation_show(&skipped_rule.id).unwrap().1[0].status,
            "skipped_precheck"
        );
        assert_eq!(
            orch.automation_show(&pass_rule.id).unwrap().1[0].status,
            "succeeded"
        );

        // --once + --on with default +7d deadline & single-fire idempotency
        let wait_rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "wait-comment".into(),
                prompt: "resume".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: Some("github.comment subject=org/repo#7".into()),
                once: true,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        assert!(wait_rule.deadline_at.is_some());

        // Own comment ignored (loop guard)
        let own_ev = IngestedEvent {
            event_id: Some("e-own".into()),
            source: "github".into(),
            event: "comment".into(),
            subject: Some("org/repo#7".into()),
            from: Some("owner".into()),
            repo: Some("org/repo".into()),
            run: None,
            text: Some("self comment".into()),
            from_owner: true,
            payload: json!({}),
        };
        assert_eq!(
            orch.automation_ingest_event(&own_ev, &live)
                .unwrap()
                .fired_count,
            0
        );

        // External comment: dry-run does NOT consume wait rule (C1)
        let mut ext_ev = own_ev;
        ext_ev.event_id = Some("e-ext-1".into());
        ext_ev.from_owner = false;
        assert_eq!(
            orch.automation_ingest_event(&ext_ev, &dry)
                .unwrap()
                .fired_count,
            1
        );
        assert_eq!(
            orch.automation_show(&wait_rule.id).unwrap().0.status,
            AutomationStatus::Active
        );
        // Live ingest fires ONCE
        assert_eq!(
            orch.automation_ingest_event(&ext_ev, &live)
                .unwrap()
                .fired_count,
            1
        );
        assert_eq!(
            orch.automation_ingest_event(&ext_ev, &live)
                .unwrap()
                .fired_count,
            0
        );
        assert_eq!(
            orch.automation_show(&wait_rule.id).unwrap().0.status,
            AutomationStatus::Completed
        );

        // Deadline firing: dry-run does NOT expire; live expires
        let past_by = (Utc::now() - Duration::minutes(5)).to_rfc3339();
        let dl_rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "deadline-rule".into(),
                prompt: "check overdue".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: None,
                once: true,
                by_iso: Some(past_by),
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        assert_eq!(orch.automation_tick(&dry, None).unwrap().expired, 1);
        assert_eq!(
            orch.automation_show(&dl_rule.id).unwrap().0.status,
            AutomationStatus::Active
        );
        let rep2 = orch.automation_tick(&live, None).unwrap();
        assert_eq!(rep2.expired, 1);
        assert_eq!(
            orch.automation_show(&dl_rule.id).unwrap().0.status,
            AutomationStatus::Expired
        );

        // C1: missing bot fails
        let missing = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "no_such_bot".into(),
                name: "missing-bot".into(),
                prompt: "boom".into(),
                cron_expr: None,
                every_ms: Some(1_000),
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: None,
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        assert_eq!(orch.automation_tick(&live, None).unwrap().failed, 1);
        assert_eq!(
            orch.automation_show(&missing.id).unwrap().1[0].status,
            "failed"
        );

        // M7: reject bad combos
        for bad in [
            AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "bare-once".into(),
                prompt: "p".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: None,
                once: true,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            },
            AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "once-cron".into(),
                prompt: "p".into(),
                cron_expr: Some("0 * * * *".into()),
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: None,
                once: true,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            },
            AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "on-cron".into(),
                prompt: "p".into(),
                cron_expr: Some("0 * * * *".into()),
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: Some("github.push".into()),
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            },
        ] {
            assert!(
                orch.automation_create(&bad).is_err(),
                "expected err for {}",
                bad.name
            );
        }

        // M8 + L2: precheck on non-once event rule + event_id dedupe
        let ev_pre = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "ev-precheck".into(),
                prompt: "go".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: Some("exit 1".into()),
                precheck_timeout_secs: Some(5),
                on_spec: Some("github.push".into()),
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        let ev_dedupe = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "ev-dedupe".into(),
                prompt: "go".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: Some("github.push".into()),
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        let push_ev = IngestedEvent {
            event_id: Some("push-1".into()),
            source: "github".into(),
            event: "push".into(),
            subject: None,
            from: Some("ci".into()),
            repo: Some("org/repo".into()),
            run: None,
            text: Some("pushed".into()),
            from_owner: false,
            payload: json!({}),
        };
        let r_push1 = orch.automation_ingest_event(&push_ev, &live).unwrap();
        assert_eq!(r_push1.fired_count, 1);
        assert_eq!(
            orch.automation_show(&ev_pre.id).unwrap().1[0].status,
            "skipped_precheck"
        );
        assert_eq!(orch.automation_show(&ev_dedupe.id).unwrap().0.run_count, 1);
        // Replayed event_id must NOT re-fire non-once rule
        let r_push2 = orch.automation_ingest_event(&push_ev, &live).unwrap();
        assert_eq!(r_push2.fired_count, 0);
        assert_eq!(orch.automation_show(&ev_dedupe.id).unwrap().0.run_count, 1);

        // Recipes
        let pr = orch
            .automation_watch_pr("alpha", "org/repo#99", None, None, None, None)
            .unwrap();
        assert!(pr.once);
        let wf = orch
            .automation_watch_workflow(
                "alpha",
                "https://github.com/org/repo/actions/runs/42",
                Some("123"),
                Some("failure"),
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(wf.event_trigger.unwrap().event, "workflow_finished");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn n3_n6_n9_setsid_precheck_once_race_and_dry_run_skips_precheck() {
        let base = std::env::temp_dir().join(format!(
            "jeo-auto-p3-{}",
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
        orch.create_bot(crate::CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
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

        // N3: setsid child holding stdout open returns near timeout without stalling
        let pid_file = base.join("precheck_setsid.pid");
        let pre_cmd = format!(
            "python3 -c 'import os,sys,time; pid=os.fork(); \
             (os.setsid(), open(sys.argv[1],\"w\").write(str(os.getpid())), time.sleep(14)) if pid==0 else None' '{}'",
            pid_file.display()
        );
        let t0 = Instant::now();
        let (_ec, _msg, timed_out) = run_precheck_command(&pre_cmd, 1);
        let elapsed = t0.elapsed();
        assert!(timed_out);
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "stalled for {elapsed:?}"
        );
        if let Ok(pid_s) = fs::read_to_string(&pid_file) {
            if let Ok(pid) = pid_s.trim().parse::<u32>() {
                let _ = crate::signal_process_group_esrch(pid, "KILL");
            }
        }

        // N9: dry-run tick never executes precheck command across multiple ticks
        let marker = base.join("dry_precheck_ran.txt");
        let _r_dry = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "n9-dry".into(),
                prompt: "noop".into(),
                cron_expr: None,
                every_ms: Some(1_000),
                precheck_cmd: Some(format!("echo ran >> '{}'", marker.display())),
                precheck_timeout_secs: Some(5),
                on_spec: None,
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        let dry = AskOptions {
            dry_run: true,
            ..Default::default()
        };
        let _ = orch.automation_tick(&dry, None).unwrap();
        let _ = orch.automation_tick(&dry, None).unwrap();
        assert!(!marker.exists(), "dry-run must never run precheck");

        // N6: 6 distinct events racing on one --once rule leave 0 rows stuck in 'running'
        let once_rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "n6-once".into(),
                prompt: "go".into(),
                cron_expr: None,
                every_ms: None,
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: Some("github.release".into()),
                once: true,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
                chat_target: None,
                results_to: None,
            })
            .unwrap();
        let mut handles = Vec::new();
        for i in 0..6 {
            let h = orch.home.clone();
            handles.push(thread::spawn(move || {
                let mut mock = BTreeMap::new();
                mock.insert("alpha".into(), "ok".into());
                let live = AskOptions {
                    dry_run: false,
                    provider: Some(jeo_bot_ai::ProviderKind::Mock),
                    mock_replies: mock,
                    ..Default::default()
                };
                let ev = IngestedEvent {
                    event_id: Some(format!("ev-race-{i}")),
                    source: "github".into(),
                    event: "release".into(),
                    subject: None,
                    from: Some("ci".into()),
                    repo: Some("org/repo".into()),
                    run: None,
                    text: None,
                    from_owner: false,
                    payload: json!({}),
                };
                BotOrchestrator::new(h)
                    .automation_ingest_event(&ev, &live)
                    .unwrap()
                    .fired_count
            }));
        }
        let fired_sum: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(fired_sum, 1);
        let (rule_after, runs_after) = orch.automation_show(&once_rule.id).unwrap();
        assert_eq!(rule_after.status, AutomationStatus::Completed);
        assert_eq!(runs_after.len(), 1);
        assert!(runs_after.iter().all(|r| r.status != "running"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn compute_next_run_at_handles_cron_interval_wait_paused_and_event() {
        let now = DateTime::parse_from_rfc3339("2026-06-15T08:30:20Z")
            .unwrap()
            .with_timezone(&Utc);
        let base_rule = AutomationRule {
            id: "a1".into(),
            bot_slug: "alpha".into(),
            name: "test".into(),
            kind: AutomationKind::Schedule,
            status: AutomationStatus::Active,
            cron_expr: Some("0 9 * * *".into()),
            every_ms: None,
            precheck_cmd: None,
            precheck_timeout_secs: 15,
            event_trigger: None,
            once: false,
            deadline_at: None,
            prompt: "hi".into(),
            item_id: None,
            worktree_id: None,
            chat_target: "home_chat".to_string(),
            results_to: "chat".to_string(),
            last_run_at: None,
            run_count: 0,
            consecutive_failures: 0,
            max_failures: 5,
            pause_reason: None,
            created_at: "2026-06-15T08:00:00Z".into(),
            updated_at: "2026-06-15T08:00:00Z".into(),
        };
        assert_eq!(
            compute_next_run_at(&base_rule, now).as_deref(),
            Some("2026-06-15T09:00:00Z")
        );

        let mut paused = base_rule.clone();
        paused.status = AutomationStatus::Paused;
        assert_eq!(compute_next_run_at(&paused, now), None);

        let mut interval_fresh = base_rule.clone();
        interval_fresh.cron_expr = None;
        interval_fresh.every_ms = Some(60_000);
        assert_eq!(
            compute_next_run_at(&interval_fresh, now).as_deref(),
            Some("2026-06-15T08:30:20Z")
        );
        interval_fresh.last_run_at = Some("2026-06-15T08:30:00Z".into());
        assert_eq!(
            compute_next_run_at(&interval_fresh, now).as_deref(),
            Some("2026-06-15T08:31:00Z")
        );

        let mut wait_rule = base_rule.clone();
        wait_rule.kind = AutomationKind::Wait;
        wait_rule.once = true;
        wait_rule.cron_expr = None;
        wait_rule.deadline_at = Some("2026-06-22T08:30:20Z".into());
        assert_eq!(
            compute_next_run_at(&wait_rule, now).as_deref(),
            Some("2026-06-22T08:30:20Z")
        );

        let mut event_rule = base_rule;
        event_rule.kind = AutomationKind::Event;
        event_rule.cron_expr = None;
        assert_eq!(compute_next_run_at(&event_rule, now), None);
    }

    #[test]
    fn wave5b_l9_automation_chat_target_and_results_to_routing() {
        let base = std::env::temp_dir().join(format!("jeo-w5b-l9-{}", random_hex(6).unwrap()));
        let home_dir = base.join("home");
        let ws = base.join("ws");
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(home_dir);
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(crate::CreateBotParams {
            name: "Alpha".into(),
            slug: Some("alpha".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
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

        let db = home.open_db().unwrap();
        let item = db
            .create_item("alpha", "Auto target", ItemState::Working, "", "", "owner")
            .unwrap();
        let ts = now_iso();
        let mk_rule = |id: &str, ct: &str, rt: &str, iid: Option<u64>| AutomationRule {
            id: id.into(),
            bot_slug: "alpha".into(),
            name: format!("rule-{id}"),
            kind: AutomationKind::Schedule,
            status: AutomationStatus::Active,
            cron_expr: Some("0 9 * * *".into()),
            every_ms: None,
            precheck_cmd: None,
            precheck_timeout_secs: 15,
            event_trigger: None,
            once: false,
            deadline_at: None,
            prompt: "ping".into(),
            item_id: iid,
            worktree_id: None,
            chat_target: ct.into(),
            results_to: rt.into(),
            last_run_at: None,
            run_count: 0,
            consecutive_failures: 0,
            max_failures: 5,
            pause_reason: None,
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        drop(db);

        let mut mock = BTreeMap::new();
        mock.insert("alpha".into(), "pong-routed".into());
        let opts = AskOptions {
            dry_run: false,
            provider: Some(jeo_bot_ai::ProviderKind::Mock),
            mock_replies: mock,
            ..Default::default()
        };

        let (ok1, _, _) = orch.execute_automation_prompt(
            &mk_rule("r1", "home_chat", "chat", None),
            &opts,
            "test",
        );
        assert!(ok1);
        let (ok2, _, _) = orch.execute_automation_prompt(
            &mk_rule("r2", "new_chat", "slack", None),
            &opts,
            "test",
        );
        assert!(ok2);
        let (ok3, _, _) = orch.execute_automation_prompt(
            &mk_rule("r3", "thread", "item", Some(item.id)),
            &opts,
            "test",
        );
        assert!(ok3);

        let chats = orch.bot_chats_list(Some("alpha"), true).unwrap();
        assert!(chats
            .iter()
            .any(|c| c.kind == jeo_bot_types::BotChatKind::Home));
        assert!(chats
            .iter()
            .any(|c| c.kind == jeo_bot_types::BotChatKind::Job));
        assert!(chats
            .iter()
            .any(|c| c.kind == jeo_bot_types::BotChatKind::Thread && c.title == "automation:r3"));

        let db = home.open_db().unwrap();
        let det = db.get_item_detail(item.id).unwrap().unwrap();
        assert!(det
            .events
            .iter()
            .any(|e| e.kind == "automation_result" && e.message.contains("pong-routed")));
        let mail = db.list_agent_mail(None, Some("alpha"), false, 20).unwrap();
        assert!(mail
            .iter()
            .any(|m| m.subject.contains("[Automation -> chat]") && m.chat_id.is_some()));
        assert!(mail.iter().any(|m| {
            m.subject
                .contains("[Automation -> internal_bot_mail (slack)]")
                && m.chat_id.is_some()
        }));
        let _ = fs::remove_dir_all(&base);
    }
}
