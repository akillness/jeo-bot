//! Bounded multi-task executor and `NeedsConfirm` inbox backed by SQLite v4
//! (`tasks` / `task_events`) and the `task_fsm` Rattle mirror.

use crate::{AskOptions, BotOrchestrator, BotsError, ChatMessage};
use jeo_bot_policy::{clamp_task_title, is_terminal_state, redact_secrets, MAX_CONCURRENT_TASKS};
use jeo_bot_store::{CompleteTaskInput, NewTaskInput, StateDb, StoreError};
use jeo_bot_types::{
    BotConfig, ExecutionMode, TaskActivityEvent, TaskCounts, TaskProgressSignal, TaskRecord,
    TaskState,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_STALE_TASK_SECS: i64 = 120;
pub const TASK_LEASE_TTL_MS: i64 = 30_000;
const TASK_HEARTBEAT_INTERVAL_SECS: u64 = 10;

pub const CONFIRM_OPT_PROCEED: &str = "Proceed as requested";
pub const CONFIRM_OPT_DRY_RUN: &str = "Run read-only / dry-run instead";
pub const CONFIRM_OPT_CANCEL: &str = "Cancel task";

#[derive(Debug, Clone, Default)]
pub struct SubmitTaskOptions {
    pub ask: AskOptions,
    pub mode: Option<ExecutionMode>,
    pub title: Option<String>,
    pub parent_task_id: Option<u64>,
    pub require_confirm: bool,
}

#[derive(Debug, Clone)]
pub struct ConfirmSpec {
    pub question: String,
    pub options: Vec<String>,
}

/// Deterministic check for prompts that should pause in `NeedsConfirm` before executing.
/// Avoids false positives on benign informational questions.
pub fn detect_confirmation_requirement(
    bot: &BotConfig,
    prompt: &str,
    explicit_confirm: bool,
    dry_run: bool,
) -> Option<ConfirmSpec> {
    if explicit_confirm {
        return Some(ConfirmSpec {
            question: format!(
                "Confirm execution for @{}: {}",
                bot.slug,
                clamp_task_title(prompt)
            ),
            options: vec![
                CONFIRM_OPT_PROCEED.to_string(),
                CONFIRM_OPT_DRY_RUN.to_string(),
                CONFIRM_OPT_CANCEL.to_string(),
            ],
        });
    }
    if dry_run {
        return None;
    }
    let lower = prompt.to_ascii_lowercase();
    let trimmed = lower.trim();
    if trimmed.starts_with("explain ")
        || trimmed.starts_with("what is ")
        || trimmed.starts_with("how does ")
        || trimmed.starts_with("describe ")
    {
        return None;
    }
    const HIGH_RISK_PHRASES: &[&str] = &[
        "rm -rf",
        "force push",
        "git push --force",
        "drop table",
        "delete all ",
        "destroy production",
        "wipe database",
        "rotate production",
        "publish to npm",
        "npm publish",
    ];
    let matched = HIGH_RISK_PHRASES.iter().find(|p| lower.contains(*p));
    matched.map(|phrase| ConfirmSpec {
        question: format!(
            "High-impact action detected ('{phrase}') for @{}. How should this task proceed?",
            bot.slug
        ),
        options: vec![
            CONFIRM_OPT_PROCEED.to_string(),
            CONFIRM_OPT_DRY_RUN.to_string(),
            CONFIRM_OPT_CANCEL.to_string(),
        ],
    })
}

/// Shared provider/model/mode normalization and Item 60 `N1` enforcement used by
/// both `TaskExecutor::submit_task` and `BotOrchestrator::submit_task_headless`.
fn resolve_task_target_and_mode(
    orch: &BotOrchestrator,
    bot: &BotConfig,
    ask: &mut AskOptions,
    explicit_mode: Option<&ExecutionMode>,
) -> Result<String, BotsError> {
    if let Some(mode) = explicit_mode {
        match mode {
            ExecutionMode::Auto => {
                ask.provider = None;
                ask.model = None;
                ask.router_profile = None;
            }
            ExecutionMode::Router { profile } => {
                ask.provider = Some(jeo_bot_ai::ProviderKind::Router);
                ask.model = None;
                ask.router_profile = Some(*profile);
            }
            ExecutionMode::Pinned { provider, model } => {
                let kind =
                    jeo_bot_ai::ProviderKind::from_str(provider).map_err(BotsError::InvalidArg)?;
                if kind == jeo_bot_ai::ProviderKind::Router {
                    return Err(BotsError::InvalidArg(
                        "router mode cannot pin a model; use router:<profile>".to_string(),
                    ));
                }
                ask.provider = Some(kind);
                ask.model = model.clone();
                ask.router_profile = None;
            }
        }
    }

    let effective_provider = match ask.provider {
        Some(p) => Some(p),
        None => bot
            .provider
            .as_deref()
            .map(|p| jeo_bot_ai::ProviderKind::from_str(p).map_err(BotsError::InvalidArg))
            .transpose()?,
    };
    if effective_provider == Some(jeo_bot_ai::ProviderKind::Router)
        && ask.model.as_deref().is_some_and(|m| !m.trim().is_empty())
    {
        return Err(BotsError::InvalidArg(
            "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local>"
                .to_string(),
        ));
    }
    if effective_provider == Some(jeo_bot_ai::ProviderKind::Router) {
        ask.model = None;
    }

    let mode_label = match explicit_mode {
        Some(ExecutionMode::Router { profile }) => format!("router:{profile}"),
        Some(ExecutionMode::Pinned { provider, model }) => {
            let norm = jeo_bot_ai::ProviderKind::from_str(provider)
                .map(|p| p.as_str().to_string())
                .unwrap_or_else(|_| provider.clone());
            let m = model.as_deref().unwrap_or("default");
            format!("pinned:{norm}/{m}")
        }
        Some(ExecutionMode::Auto) | None => match effective_provider {
            Some(jeo_bot_ai::ProviderKind::Router) => {
                let prof = ask.router_profile.unwrap_or_default();
                format!("router:{prof}")
            }
            Some(p) => {
                let m = ask
                    .model
                    .as_deref()
                    .or(bot.model.as_deref())
                    .unwrap_or("default");
                format!("pinned:{}/{m}", p.as_str())
            }
            None => {
                let prof = ask.router_profile.unwrap_or_default();
                if orch.home.load_router_config()?.is_some() {
                    format!("router:{prof}")
                } else {
                    "auto".to_string()
                }
            }
        },
    };
    Ok(mode_label)
}

fn validate_same_bot_parent(
    db: &StateDb,
    bot_slug: &str,
    parent_task_id: Option<u64>,
) -> Result<(), BotsError> {
    let Some(parent_id) = parent_task_id else {
        return Ok(());
    };
    let parent = db
        .get_task(parent_id)?
        .ok_or(BotsError::Store(StoreError::TaskNotFound(parent_id)))?;
    if parent.bot_slug != bot_slug {
        return Err(BotsError::InvalidArg(format!(
            "parent task #{parent_id} belongs to another bot and cannot be followed up from '@{bot_slug}'"
        )));
    }
    Ok(())
}

struct TaskRuntimeOptions {
    ask: AskOptions,
    confirmed: bool,
    confirmed_label: Option<String>,
    require_confirm: bool,
}

struct ExecutorShared {
    orch: BotOrchestrator,
    event_tx: Mutex<Option<Sender<TaskActivityEvent>>>,
    /// Strict lock ordering: `claim_gate` -> `state`. Never hold `claim_gate`
    /// across `ask()`, `emit_shared()`, or `cv.wait_timeout()`.
    claim_gate: Mutex<()>,
    state: Mutex<ExecutorState>,
    cv: Condvar,
    shutdown: AtomicBool,
    owner_pid: u32,
}

#[derive(Default)]
struct ExecutorState {
    runtime_opts: BTreeMap<u64, TaskRuntimeOptions>,
    cancelled: BTreeSet<u64>,
    #[cfg(test)]
    panic_tasks: BTreeSet<u64>,
}

struct TaskLeaseGuard<'a> {
    db: &'a StateDb,
    key: String,
}

impl Drop for TaskLeaseGuard<'_> {
    fn drop(&mut self) {
        let _ = self.db.release_lease(&self.key);
    }
}

pub struct TaskExecutor {
    shared: Arc<ExecutorShared>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl TaskExecutor {
    pub fn start(
        orch: BotOrchestrator,
        event_tx: Option<Sender<TaskActivityEvent>>,
    ) -> Result<Self, BotsError> {
        orch.home.init()?;
        let db = orch.home.open_db()?;
        let recovered =
            db.recover_stale_running_tasks(std::process::id(), DEFAULT_STALE_TASK_SECS)?;
        if let Some(ref tx) = event_tx {
            for task in recovered {
                let _ = tx.send(TaskActivityEvent::Failed(task));
            }
        }
        drop(db);

        let shared = Arc::new(ExecutorShared {
            orch,
            event_tx: Mutex::new(event_tx),
            claim_gate: Mutex::new(()),
            state: Mutex::new(ExecutorState::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            owner_pid: std::process::id(),
        });

        let mut workers = Vec::with_capacity(MAX_CONCURRENT_TASKS as usize);
        for idx in 0..MAX_CONCURRENT_TASKS {
            let shared_clone = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("jeo-bot-task-{idx}"))
                .spawn(move || worker_loop(shared_clone))?;
            workers.push(handle);
        }

        Ok(Self {
            shared,
            workers: Mutex::new(workers),
        })
    }

    #[cfg(test)]
    fn inject_panic_for_test(&self, task_id: u64) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.panic_tasks.insert(task_id);
        }
    }

    pub fn submit_task(
        &self,
        bot_slug: &str,
        prompt: &str,
        opts: SubmitTaskOptions,
    ) -> Result<TaskRecord, BotsError> {
        let trimmed_prompt = prompt.trim();
        if trimmed_prompt.is_empty() {
            return Err(BotsError::InvalidArg("prompt cannot be empty".to_string()));
        }
        let bot = self.shared.orch.home.load_bot(bot_slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(bot_slug.to_string()));
        }

        let mut ask = opts.ask;
        let mode_label =
            resolve_task_target_and_mode(&self.shared.orch, &bot, &mut ask, opts.mode.as_ref())?;
        let (resolved_thinking, _source) = self
            .shared
            .orch
            .resolve_thinking_level(ask.thinking, &bot)?;
        let title_raw = opts.title.as_deref().unwrap_or(trimmed_prompt);
        let title = clamp_task_title(title_raw);

        let confirm_spec = detect_confirmation_requirement(
            &bot,
            trimmed_prompt,
            opts.require_confirm,
            ask.dry_run,
        );
        let new_input = NewTaskInput {
            bot_slug: bot.slug.clone(),
            title,
            prompt: trimmed_prompt.to_string(),
            mode: mode_label,
            requested_thinking: resolved_thinking,
            parent_task_id: opts.parent_task_id,
        };

        let db = self.shared.orch.home.open_db()?;
        validate_same_bot_parent(&db, &bot.slug, opts.parent_task_id)?;

        // Hold `claim_gate` so runtime_opts and initial state are visible atomically
        // before any in-process worker can claim this task.
        let (task, needs_confirm) = {
            let _gate = self
                .shared
                .claim_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let (task, needs_confirm) = match confirm_spec {
                Some(spec) => (
                    db.create_task_needing_confirm(new_input, &spec.question, &spec.options)?,
                    true,
                ),
                None => (db.create_task(new_input)?, false),
            };
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.runtime_opts.insert(
                task.id,
                TaskRuntimeOptions {
                    ask,
                    confirmed: !needs_confirm,
                    confirmed_label: None,
                    require_confirm: opts.require_confirm,
                },
            );
            (task, needs_confirm)
        };
        drop(db);

        if needs_confirm {
            self.emit(TaskActivityEvent::NeedsConfirm(task.clone()));
        } else {
            self.emit(TaskActivityEvent::Submitted(task.clone()));
            self.shared.cv.notify_one();
        }
        Ok(task)
    }

    pub fn confirm_task(&self, task_id: u64, choice_index: usize) -> Result<TaskRecord, BotsError> {
        let db = self.shared.orch.home.open_db()?;
        let updated = {
            let _gate = self
                .shared
                .claim_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let updated =
                db.confirm_task_with_cancel_label(task_id, choice_index, Some(CONFIRM_OPT_CANCEL))?;
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if updated.state == TaskState::Cancelled {
                st.runtime_opts.remove(&task_id);
                st.cancelled.remove(&task_id);
            } else {
                let choice_label = updated.confirm_choice_label.clone();
                let entry = st
                    .runtime_opts
                    .entry(task_id)
                    .or_insert_with(|| TaskRuntimeOptions {
                        ask: AskOptions::default(),
                        confirmed: true,
                        confirmed_label: None,
                        require_confirm: false,
                    });
                entry.confirmed = true;
                entry.require_confirm = false;
                entry.confirmed_label = choice_label.clone();
                if choice_label.as_deref() == Some(CONFIRM_OPT_DRY_RUN) {
                    entry.ask.dry_run = true;
                }
            }
            updated
        };

        if updated.state == TaskState::Cancelled {
            self.emit(TaskActivityEvent::Cancelled(updated.clone()));
        } else {
            self.emit(TaskActivityEvent::Updated(updated.clone()));
            self.shared.cv.notify_one();
        }
        Ok(updated)
    }

    pub fn cancel_task(&self, task_id: u64, reason: Option<&str>) -> Result<TaskRecord, BotsError> {
        let db = self.shared.orch.home.open_db()?;
        let cancelled = db.cancel_task(task_id, reason)?;
        {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.cancelled.insert(task_id);
            st.runtime_opts.remove(&task_id);
        }
        self.emit(TaskActivityEvent::Cancelled(cancelled.clone()));
        self.shared.cv.notify_all();
        Ok(cancelled)
    }

    pub fn list_tasks(
        &self,
        bot_slug: Option<&str>,
        state: Option<TaskState>,
        limit: usize,
    ) -> Result<Vec<TaskRecord>, BotsError> {
        let db = self.shared.orch.home.open_db()?;
        Ok(db.list_tasks(bot_slug, state, limit)?)
    }

    pub fn counts(&self) -> Result<TaskCounts, BotsError> {
        let db = self.shared.orch.home.open_db()?;
        Ok(db.task_counts()?)
    }

    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
    }

    pub fn shutdown_and_join(&self) {
        self.shutdown();
        let handles: Vec<JoinHandle<()>> = {
            let mut w = self.workers.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *w)
        };
        for h in handles {
            let _ = h.join();
        }
    }

    fn emit(&self, ev: TaskActivityEvent) {
        if let Ok(guard) = self.shared.event_tx.lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.send(ev);
            }
        }
    }
}

impl Drop for TaskExecutor {
    fn drop(&mut self) {
        // Signal workers to exit without blocking interactive shutdown for up to 120s
        // on in-flight HTTP/CLI requests. Tests call `shutdown_and_join()` explicitly.
        self.shutdown();
    }
}

fn emit_shared(shared: &ExecutorShared, ev: TaskActivityEvent) {
    if let Ok(guard) = shared.event_tx.lock() {
        if let Some(ref tx) = *guard {
            let _ = tx.send(ev);
        }
    }
}

fn worker_loop(shared: Arc<ExecutorShared>) {
    loop {
        if shared.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let claimed_with_opts = {
            let _gate = shared.claim_gate.lock().unwrap_or_else(|e| e.into_inner());
            let claimed = match shared.orch.home.open_db() {
                Ok(db) => db.claim_next_queued_task(shared.owner_pid).ok().flatten(),
                Err(_) => None,
            };
            claimed.map(|task| {
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let pre_cancelled = st.cancelled.remove(&task.id);
                let rt = if pre_cancelled {
                    st.runtime_opts.remove(&task.id);
                    None
                } else {
                    st.runtime_opts.remove(&task.id)
                };
                (task, pre_cancelled, rt)
            })
        };

        let Some((task, pre_cancelled, runtime)) = claimed_with_opts else {
            let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            let _ = shared.cv.wait_timeout(guard, Duration::from_millis(80));
            continue;
        };

        let task_id = task.id;
        if pre_cancelled {
            if let Ok(db) = shared.orch.home.open_db() {
                if let Ok(c) = db.cancel_task(task_id, Some("cancelled before execution")) {
                    emit_shared(&shared, TaskActivityEvent::Cancelled(c));
                }
            }
            continue;
        }

        let res = catch_unwind(AssertUnwindSafe(|| {
            run_claimed_task(&shared, task, runtime)
        }));
        if res.is_err() {
            let err_msg = "task worker panicked unexpectedly";
            if let Ok(db) = shared.orch.home.open_db() {
                if let Ok(failed) = db.fail_task(task_id, err_msg, None) {
                    emit_shared(&shared, TaskActivityEvent::Failed(failed));
                }
            }
            if let Ok(mut st) = shared.state.lock() {
                st.runtime_opts.remove(&task_id);
            }
        }
    }
}

fn run_claimed_task(
    shared: &Arc<ExecutorShared>,
    task: TaskRecord,
    runtime: Option<TaskRuntimeOptions>,
) {
    let task_id = task.id;
    let db = match shared.orch.home.open_db() {
        Ok(d) => d,
        Err(_) => return,
    };

    let lease_key = format!("task-run:{task_id}");
    match db.try_acquire_lease(&lease_key, TASK_LEASE_TTL_MS) {
        Ok(true) => {}
        Ok(false) => {
            // Another live worker already owns this task lease; do not double-execute.
            return;
        }
        Err(e) => {
            let msg = redact_secrets(&e.to_string()).text;
            if let Ok(failed) = db.fail_task(task_id, &msg, None) {
                emit_shared(shared, TaskActivityEvent::Failed(failed));
            }
            return;
        }
    }
    let _lease = TaskLeaseGuard {
        db: &db,
        key: lease_key,
    };

    emit_shared(shared, TaskActivityEvent::Updated(task.clone()));

    #[cfg(test)]
    {
        let should_panic = shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .panic_tasks
            .remove(&task_id);
        if should_panic {
            panic!("intentional test panic for task {task_id}");
        }
    }

    let bot = match shared.orch.home.load_bot(&task.bot_slug) {
        Ok(b) => b,
        Err(e) => {
            let msg = redact_secrets(&e.to_string()).text;
            if let Ok(failed) = db.fail_task(task_id, &msg, None) {
                emit_shared(shared, TaskActivityEvent::Failed(failed));
            }
            return;
        }
    };

    let (mut ask_opts, already_confirmed, confirmed_label, require_confirm) = match runtime {
        Some(rt) => (rt.ask, rt.confirmed, rt.confirmed_label, rt.require_confirm),
        None => {
            let mut fallback = AskOptions {
                thinking: Some(task.requested_thinking),
                ..Default::default()
            };
            if let Ok(mode) = jeo_bot_types::parse_execution_mode(&task.mode) {
                match mode {
                    ExecutionMode::Auto => {}
                    ExecutionMode::Router { profile } => {
                        fallback.provider = Some(jeo_bot_ai::ProviderKind::Router);
                        fallback.router_profile = Some(profile);
                    }
                    ExecutionMode::Pinned { provider, model } => {
                        if let Ok(p) = jeo_bot_ai::ProviderKind::from_str(&provider) {
                            fallback.provider = Some(p);
                            fallback.model = model;
                        }
                    }
                }
            }
            let confirmed = task.confirm_choice_index.is_some();
            if task.confirm_choice_label.as_deref() == Some(CONFIRM_OPT_DRY_RUN) {
                fallback.dry_run = true;
            }
            (
                fallback,
                confirmed,
                task.confirm_choice_label.clone(),
                false,
            )
        }
    };

    if confirmed_label.as_deref() == Some(CONFIRM_OPT_CANCEL) {
        if let Ok(cancelled) = db.cancel_task(task_id, Some("cancelled via confirmation choice")) {
            emit_shared(shared, TaskActivityEvent::Cancelled(cancelled));
        }
        return;
    }

    if !already_confirmed {
        if let Some(spec) =
            detect_confirmation_requirement(&bot, &task.prompt, require_confirm, ask_opts.dry_run)
        {
            let _gate = shared.claim_gate.lock().unwrap_or_else(|e| e.into_inner());
            match db.request_task_confirmation(task_id, &spec.question, &spec.options) {
                Ok(waiting) => {
                    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.runtime_opts.insert(
                        task_id,
                        TaskRuntimeOptions {
                            ask: ask_opts,
                            confirmed: false,
                            confirmed_label: None,
                            require_confirm,
                        },
                    );
                    drop(st);
                    drop(_gate);
                    emit_shared(shared, TaskActivityEvent::NeedsConfirm(waiting));
                }
                Err(e) => {
                    drop(_gate);
                    let msg = redact_secrets(&e.to_string()).text;
                    if let Ok(failed) = db.fail_task(task_id, &msg, None) {
                        emit_shared(shared, TaskActivityEvent::Failed(failed));
                    }
                }
            }
            return;
        }
    }

    if let Some(parent_id) = task.parent_task_id {
        if let Ok(Some(parent)) = db.get_task(parent_id) {
            if parent.bot_slug == task.bot_slug && ask_opts.history.is_empty() {
                ask_opts.history.push(ChatMessage {
                    role: "user".to_string(),
                    content: parent.prompt,
                });
                if let Some(ans) = parent.result_text {
                    ask_opts.history.push(ChatMessage {
                        role: "assistant".to_string(),
                        content: ans,
                    });
                }
            }
        }
    }

    // Bridge progress signals AND send periodic lease/updated_at heartbeats safely
    // via `renew_task_lease_and_touch` (never stealing `in_proc_leases` ownership).
    let (prog_tx, prog_rx) = mpsc::channel::<TaskProgressSignal>();
    ask_opts.progress_tx = Some(prog_tx);

    let bridge_home = shared.orch.home.clone();
    let bridge_shared = Arc::clone(shared);
    let bridge_handle = thread::spawn(move || {
        let mut fallback_count = 0u32;
        if let Ok(bdb) = bridge_home.open_db() {
            loop {
                match prog_rx.recv_timeout(Duration::from_secs(TASK_HEARTBEAT_INTERVAL_SECS)) {
                    Ok(sig) => {
                        let _ = bdb.renew_task_lease_and_touch(task_id, TASK_LEASE_TTL_MS);
                        let ev_opt = match sig {
                            TaskProgressSignal::Stage { stage, message } => bdb
                                .update_task_stage(
                                    task_id, &stage, None, None, "stage", &message, None,
                                )
                                .ok()
                                .flatten(),
                            TaskProgressSignal::RouteSelected {
                                provider,
                                model,
                                profile,
                                effective_thinking,
                            } => {
                                let summary = format!("{provider}/{model}");
                                let payload = json!({
                                    "provider": provider,
                                    "model": model,
                                    "profile": profile,
                                    "effective_thinking": effective_thinking.as_str(),
                                });
                                bdb.update_task_stage(
                                    task_id,
                                    "routed",
                                    Some(&summary),
                                    None,
                                    "route_selected",
                                    &format!(
                                        "Selected {provider}/{model} (think:{effective_thinking})"
                                    ),
                                    Some(&payload),
                                )
                                .ok()
                                .flatten()
                            }
                            TaskProgressSignal::Fallback {
                                from_provider,
                                from_model,
                                to_provider,
                                to_model,
                                hop,
                                reason,
                            } => {
                                fallback_count = fallback_count.max(hop);
                                let summary = format!("{to_provider}/{to_model}");
                                let msg = format!(
                                    "Fallback hop {hop}: {from_provider}/{from_model} -> {to_provider}/{to_model} ({reason})"
                                );
                                let payload = json!({
                                    "from_provider": from_provider,
                                    "from_model": from_model,
                                    "to_provider": to_provider,
                                    "to_model": to_model,
                                    "hop": hop,
                                    "reason": reason,
                                });
                                bdb.update_task_stage(
                                    task_id,
                                    "fallback",
                                    Some(&summary),
                                    Some(fallback_count),
                                    "fallback",
                                    &msg,
                                    Some(&payload),
                                )
                                .ok()
                                .flatten()
                            }
                        };
                        if let Some(ev) = ev_opt {
                            emit_shared(&bridge_shared, TaskActivityEvent::Event(ev));
                            if let Ok(Some(latest)) = bdb.get_task(task_id) {
                                if !is_terminal_state(latest.state) {
                                    emit_shared(&bridge_shared, TaskActivityEvent::Updated(latest));
                                }
                            }
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let _ = bdb.renew_task_lease_and_touch(task_id, TASK_LEASE_TTL_MS);
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        }
    });

    let start = Instant::now();
    let ask_result = shared.orch.ask(&task.bot_slug, &task.prompt, &ask_opts);
    // Drop sender so the progress bridge thread drains and terminates before finalizing.
    drop(ask_opts.progress_tx.take());
    let _ = bridge_handle.join();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    let is_cancelled = shared
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cancelled
        .remove(&task_id);
    if is_cancelled {
        return;
    }

    match ask_result {
        Ok(resp) => {
            let route_summary = Some(format!("{}/{}", resp.provider.as_str(), resp.model));
            let fallback_count = resp
                .router_trace
                .as_ref()
                .map_or(0, |t| t.fallback_attempts as u32);
            let input = CompleteTaskInput {
                provider: Some(resp.provider.as_str().to_string()),
                model: Some(resp.model.clone()),
                effective_thinking: resp.thinking_level,
                thinking_note: resp.thinking_note.clone(),
                route_summary,
                fallback_count,
                latency_ms: Some(elapsed_ms),
                result_text: resp.text,
            };
            match db
                .complete_task(task_id, input.clone())
                .or_else(|e| match e {
                    StoreError::Conflict(_) => Err(e),
                    _ => db.complete_task(task_id, input),
                }) {
                Ok(done) => emit_shared(shared, TaskActivityEvent::Completed(done)),
                Err(StoreError::Conflict(_)) => {}
                Err(e) => {
                    let msg = redact_secrets(&e.to_string()).text;
                    if let Ok(failed) = db.fail_task(task_id, &msg, Some(elapsed_ms)) {
                        emit_shared(shared, TaskActivityEvent::Failed(failed));
                    }
                }
            }
        }
        Err(err) => {
            let msg = redact_secrets(&err.to_string()).text;
            if let Ok(failed) = db.fail_task(task_id, &msg, Some(elapsed_ms)) {
                emit_shared(shared, TaskActivityEvent::Failed(failed));
            }
        }
    }
}

impl BotOrchestrator {
    pub fn recover_stale_tasks(&self) -> Result<Vec<TaskRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.recover_stale_running_tasks(std::process::id(), DEFAULT_STALE_TASK_SECS)?)
    }

    pub fn submit_task_headless(
        &self,
        bot_slug: &str,
        prompt: &str,
        mut opts: SubmitTaskOptions,
    ) -> Result<TaskRecord, BotsError> {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return Err(BotsError::InvalidArg("prompt cannot be empty".to_string()));
        }
        let bot = self.home.load_bot(bot_slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(bot_slug.to_string()));
        }
        let mode_label =
            resolve_task_target_and_mode(self, &bot, &mut opts.ask, opts.mode.as_ref())?;
        let (resolved_thinking, _src) = self.resolve_thinking_level(opts.ask.thinking, &bot)?;
        let title = clamp_task_title(opts.title.as_deref().unwrap_or(trimmed));
        let confirm_spec =
            detect_confirmation_requirement(&bot, trimmed, opts.require_confirm, opts.ask.dry_run);
        let new_input = NewTaskInput {
            bot_slug: bot.slug.clone(),
            title,
            prompt: trimmed.to_string(),
            mode: mode_label,
            requested_thinking: resolved_thinking,
            parent_task_id: opts.parent_task_id,
        };
        let db = self.home.open_db()?;
        validate_same_bot_parent(&db, &bot.slug, opts.parent_task_id)?;
        let task = match confirm_spec {
            Some(spec) => {
                db.create_task_needing_confirm(new_input, &spec.question, &spec.options)?
            }
            None => db.create_task(new_input)?,
        };
        Ok(task)
    }

    pub fn list_tasks(
        &self,
        bot_slug: Option<&str>,
        state: Option<TaskState>,
        limit: usize,
    ) -> Result<Vec<TaskRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_tasks(bot_slug, state, limit)?)
    }

    pub fn show_task(
        &self,
        task_id: u64,
        events_limit: usize,
    ) -> Result<(TaskRecord, Vec<jeo_bot_types::TaskEventRecord>), BotsError> {
        let db = self.home.open_db()?;
        let task = db
            .get_task(task_id)?
            .ok_or_else(|| BotsError::Store(StoreError::TaskNotFound(task_id)))?;
        let events = db.list_task_events(task_id, 0, events_limit)?;
        Ok((task, events))
    }

    pub fn cancel_task(&self, task_id: u64, reason: Option<&str>) -> Result<TaskRecord, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.cancel_task(task_id, reason)?)
    }

    pub fn confirm_task_headless(
        &self,
        task_id: u64,
        choice_index: usize,
    ) -> Result<TaskRecord, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.confirm_task_with_cancel_label(task_id, choice_index, Some(CONFIRM_OPT_CANCEL))?)
    }

    pub fn task_counts(&self) -> Result<TaskCounts, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.task_counts()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::{AccessMode, ThinkingLevel};
    use std::fs;

    fn setup_orch(tag: &str) -> (std::path::PathBuf, BotOrchestrator) {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-tasks-{tag}-{}", random_hex(6).unwrap()));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Secretary".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            thinking: Some(ThinkingLevel::Medium),
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        (dir, orch)
    }

    fn wait_for_state(
        orch: &BotOrchestrator,
        task_id: u64,
        want: TaskState,
        timeout: Duration,
    ) -> TaskRecord {
        let deadline = Instant::now() + timeout;
        loop {
            let (t, _) = orch.show_task(task_id, 20).unwrap();
            if t.state == want {
                return t;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for task {task_id} to reach {want:?}, got {:?}",
                t.state
            );
            thread::sleep(Duration::from_millis(15));
        }
    }

    #[test]
    fn submit_is_fast_and_parallel_tasks_complete_with_events() {
        let (dir, orch) = setup_orch("par");
        let (tx, rx) = mpsc::channel();
        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), Some(tx)).unwrap();

        let t0 = Instant::now();
        let mut ids = Vec::new();
        for i in 0..4 {
            let mut mock = BTreeMap::new();
            mock.insert("sec".to_string(), format!("reply-{i}"));
            let rec = exec
                .submit_task(
                    "sec",
                    &format!("task prompt {i}"),
                    SubmitTaskOptions {
                        ask: AskOptions {
                            dry_run: true,
                            mock_replies: mock,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap();
            ids.push(rec.id);
        }
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "submitting 4 tasks should return immediately"
        );

        for (i, id) in ids.iter().enumerate() {
            let done = wait_for_state(&orch, *id, TaskState::Done, Duration::from_secs(5));
            assert_eq!(
                done.result_text.as_deref(),
                Some(format!("reply-{i}").as_str())
            );
            assert_eq!(done.effective_thinking, Some(ThinkingLevel::Medium));
        }

        let mut saw_submitted = 0usize;
        let mut saw_completed = 0usize;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                TaskActivityEvent::Submitted(_) => saw_submitted += 1,
                TaskActivityEvent::Completed(_) => saw_completed += 1,
                _ => {}
            }
        }
        assert_eq!(saw_submitted, 4);
        assert_eq!(saw_completed, 4);
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn needs_confirm_leaves_parallel_tasks_unblocked_and_rejects_double_confirm() {
        let (dir, orch) = setup_orch("confirm");
        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();

        let mut mock_confirm = BTreeMap::new();
        mock_confirm.insert("sec".into(), "confirmed-ok".into());
        let confirm_task = exec
            .submit_task(
                "sec",
                "run risky operation",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: mock_confirm,
                        ..Default::default()
                    },
                    require_confirm: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(confirm_task.state, TaskState::NeedsConfirm);
        let waiting = wait_for_state(
            &orch,
            confirm_task.id,
            TaskState::NeedsConfirm,
            Duration::from_secs(5),
        );
        assert_eq!(waiting.confirm_options.len(), 3);

        let mut mock_par = BTreeMap::new();
        mock_par.insert("sec".into(), "parallel-ok".into());
        let other = exec
            .submit_task(
                "sec",
                "benign parallel question",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: mock_par,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        let other_done = wait_for_state(&orch, other.id, TaskState::Done, Duration::from_secs(5));
        assert_eq!(other_done.result_text.as_deref(), Some("parallel-ok"));

        // Confirming wrong task id must fail cleanly.
        assert!(exec.confirm_task(other.id, 0).is_err());

        // Valid confirm resumes exact task and double-confirm fails.
        exec.confirm_task(confirm_task.id, 0).unwrap();
        assert!(exec.confirm_task(confirm_task.id, 0).is_err());
        let done = wait_for_state(
            &orch,
            confirm_task.id,
            TaskState::Done,
            Duration::from_secs(5),
        );
        assert_eq!(done.result_text.as_deref(), Some("confirmed-ok"));

        // Choosing dry-run option forces dry_run=true cleanly.
        let dry_confirm = exec
            .submit_task(
                "sec",
                "destroy production cache",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: false,
                        provider: Some(jeo_bot_ai::ProviderKind::Anthropic),
                        ..Default::default()
                    },
                    require_confirm: true,
                    ..Default::default()
                },
            )
            .unwrap();
        exec.confirm_task(dry_confirm.id, 1).unwrap();
        let dry_done = wait_for_state(
            &orch,
            dry_confirm.id,
            TaskState::Done,
            Duration::from_secs(5),
        );
        assert_eq!(dry_done.provider.as_deref(), Some("mock"));

        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn worker_panic_marks_failed_and_cancel_option_cancels_cleanly() {
        let (dir, orch) = setup_orch("panic");
        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();

        let panic_task = exec
            .submit_task(
                "sec",
                "confirm then panic",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    require_confirm: true,
                    ..Default::default()
                },
            )
            .unwrap();
        exec.inject_panic_for_test(panic_task.id);
        exec.confirm_task(panic_task.id, 0).unwrap();
        let failed = wait_for_state(
            &orch,
            panic_task.id,
            TaskState::Failed,
            Duration::from_secs(5),
        );
        assert!(failed
            .error_text
            .as_deref()
            .unwrap_or("")
            .contains("panicked"));

        let cancel_me = exec
            .submit_task(
                "sec",
                "cancel via confirm choice",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    require_confirm: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let cancelled = exec.confirm_task(cancel_me.id, 2).unwrap();
        assert_eq!(cancelled.state, TaskState::Cancelled);
        // Double confirm must fail cleanly.
        assert!(exec.confirm_task(cancel_me.id, 0).is_err());

        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn followup_task_inherits_parent_result_and_blocks_cross_bot_parent() {
        let (dir, orch) = setup_orch("followup");
        let ws = dir.join("ws");
        orch.create_bot(CreateBotParams {
            name: "Other".into(),
            slug: Some("other".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: Some("router".into()),
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // Headless N1 invariant against router bot's saved provider.
        assert!(orch
            .submit_task_headless(
                "other",
                "should fail",
                SubmitTaskOptions {
                    ask: AskOptions {
                        model: Some("opus".into()),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            )
            .is_err());

        // Headless require_confirm persists directly as NeedsConfirm.
        let hc = orch
            .submit_task_headless(
                "other",
                "confirm headless",
                SubmitTaskOptions {
                    require_confirm: true,
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(hc.state, TaskState::NeedsConfirm);
        assert_eq!(hc.mode, "router:default");
        assert_eq!(
            orch.confirm_task_headless(hc.id, 2).unwrap().state,
            TaskState::Cancelled
        );

        let db = orch.home.open_db().unwrap();
        let stale = db
            .create_task(NewTaskInput {
                bot_slug: "sec".into(),
                title: "stale".into(),
                prompt: "stale".into(),
                mode: "auto".into(),
                requested_thinking: ThinkingLevel::Auto,
                parent_task_id: None,
            })
            .unwrap();
        db.claim_task_running(stale.id, 999_999).unwrap();
        drop(db);

        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();
        let (recovered, _) = orch.show_task(stale.id, 10).unwrap();
        assert_eq!(recovered.state, TaskState::Failed);

        let mut mock1 = BTreeMap::new();
        mock1.insert("sec".into(), "first-answer".into());
        let parent = exec
            .submit_task(
                "sec",
                "first question",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: mock1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        wait_for_state(&orch, parent.id, TaskState::Done, Duration::from_secs(5));

        // Cross-bot follow-up must be rejected.
        assert!(exec
            .submit_task(
                "other",
                "steal context",
                SubmitTaskOptions {
                    parent_task_id: Some(parent.id),
                    ..Default::default()
                }
            )
            .is_err());

        let mut mock2 = BTreeMap::new();
        mock2.insert("sec".into(), "followup-answer".into());
        let child = exec
            .submit_task(
                "sec",
                "elaborate please",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: mock2,
                        ..Default::default()
                    },
                    parent_task_id: Some(parent.id),
                    ..Default::default()
                },
            )
            .unwrap();
        let child_done = wait_for_state(&orch, child.id, TaskState::Done, Duration::from_secs(5));
        assert_eq!(child_done.parent_task_id, Some(parent.id));
        assert_eq!(child_done.result_text.as_deref(), Some("followup-answer"));

        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }
}
