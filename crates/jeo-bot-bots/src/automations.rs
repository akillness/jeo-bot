//! In-daemon Wave 1 automation engine supporting:
//! - `Schedule`: 5-field cron or interval + scrubbed `--precheck` command
//! - `Event`: `--on '<source>.<event> [filters]'` + own-event loop guard
//! - `Wait`: `--once` with `--on` and/or `--by` (default `+7d`) single-fire idempotency
//! - Recipes: `watch-pr` and `watch-workflow` (`github.workflow_finished`)

use crate::{AskOptions, BotOrchestrator, BotsError, MailSendRequest};
use chrono::{DateTime, Utc};
use jeo_bot_policy::{
    build_bot_child_env, build_watch_pr_spec, build_watch_workflow_spec,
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
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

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

/// Runs a scrubbed `--precheck` command with bounded timeout and Unix PGID isolation.
pub fn run_precheck_command(cmd: &str, timeout_secs: u64) -> (Option<i32>, String, bool) {
    let base_env: BTreeMap<String, String> = std::env::vars().collect();
    let child_env = build_bot_child_env(&base_env, &BTreeMap::new());
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", cmd])
        .env_clear()
        .envs(&child_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return (None, format!("precheck spawn error: {e}"), false),
    };
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(1, 300));
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                let out = child.wait_with_output();
                return match out {
                    Ok(o) => {
                        let txt = format!(
                            "{}{}",
                            String::from_utf8_lossy(&o.stdout),
                            String::from_utf8_lossy(&o.stderr)
                        );
                        (o.status.code(), redact_secrets(txt.trim()).text, false)
                    }
                    Err(e) => (None, e.to_string(), false),
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(unix)]
                    {
                        let _ = crate::signal_process_group_esrch(child.id(), "TERM");
                        thread::sleep(Duration::from_millis(80));
                        let _ = crate::signal_process_group_esrch(child.id(), "KILL");
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    return (None, "precheck timed out".to_string(), true);
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return (None, e.to_string(), false),
        }
    }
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

        let is_wait =
            req.once || (!has_schedule && (req.by_iso.is_some() || req.for_dur.is_some()));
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
        // In dry-run mode or when the bot isn't registered on disk, record deterministic output.
        if ask_opts.dry_run || self.home.load_bot(&rule.bot_slug).is_err() {
            return (
                true,
                Some(format!(
                    "[dry-run] automation '{}' ({trigger_detail}) triggered for @{}: {}",
                    rule.name, rule.bot_slug, rule.prompt
                )),
                None,
            );
        }
        match self.ask(&rule.bot_slug, &rule.prompt, ask_opts) {
            Ok(resp) => (true, Some(resp.text), None),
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
            });
        }
    }

    pub fn automation_tick(
        &self,
        ask_opts: &AskOptions,
        at: Option<DateTime<Utc>>,
    ) -> Result<AutomationTickReport, BotsError> {
        let now = at.unwrap_or_else(Utc::now);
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
                    if let Some(ref precheck) = rule.precheck_cmd {
                        let (exit_code, msg, timed_out) =
                            run_precheck_command(precheck, rule.precheck_timeout_secs);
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
                    let db = self.home.open_db()?;
                    db.record_automation_run(&run, true, !ok)?;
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
                        precheck_exit_code: None,
                        event_id: None,
                        output: out,
                        error: err,
                        started_at: started,
                        finished_at: Some(finished),
                    };
                    let db = self.home.open_db()?;
                    db.record_automation_run(&run, true, !ok)?;
                    drop(db);
                    self.wake_linked_item_after_wait(&rule, "deadline");
                    report.expired += 1;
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
            report.matched_count += 1;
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
            let started = now_iso();
            let trigger_detail = format!("{}.{}", event.source, event.event);
            let (ok, out, err) = self.execute_automation_prompt(&rule, ask_opts, &trigger_detail);
            let finished = now_iso();
            let run = AutomationRun {
                id: format!("arun_{}", &random_hex(6)?),
                automation_id: rule.id.clone(),
                bot_slug: rule.bot_slug.clone(),
                trigger_kind: trigger_detail,
                status: if ok { "succeeded" } else { "failed" }.to_string(),
                precheck_exit_code: None,
                event_id: event.event_id.clone(),
                output: out,
                error: err,
                started_at: started,
                finished_at: Some(finished),
            };
            let db = self.home.open_db()?;
            db.record_automation_run(&run, true, !ok)?;
            drop(db);
            if rule.once {
                self.wake_linked_item_after_wait(&rule, "event");
            }
            report.fired_count += 1;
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
        fs::create_dir_all(&base).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.clone()));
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
            })
            .unwrap();
        let rep = orch.automation_tick(&dry, None).unwrap();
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
            orch.automation_ingest_event(&own_ev, &dry)
                .unwrap()
                .fired_count,
            0
        );

        // External comment fires ONCE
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
            orch.automation_ingest_event(&ext_ev, &dry)
                .unwrap()
                .fired_count,
            0
        );
        assert_eq!(
            orch.automation_show(&wait_rule.id).unwrap().0.status,
            AutomationStatus::Completed
        );

        // Deadline firing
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
            })
            .unwrap();
        let rep2 = orch.automation_tick(&dry, None).unwrap();
        assert_eq!(rep2.expired, 1);
        assert_eq!(
            orch.automation_show(&dl_rule.id).unwrap().0.status,
            AutomationStatus::Expired
        );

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
}
