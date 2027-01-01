//! Bounded multi-task executor and `NeedsConfirm` inbox backed by SQLite
//! (`tasks` / `task_events`) and the `task_fsm` Rattle mirror.

use crate::chat_history::{load_chat_history, ChatPlace};
use crate::team_coding::{agent_words, coding_model, coding_question};
use crate::team_text::code;
use crate::{team_coordinator, AgentError, AskOptions, BotOrchestrator, BotsError, CancelToken};
use jeo_bot_ai::{AiError, ChatResponse};
use jeo_bot_policy::{
    can_dispatch_in_session, clamp_task_title, clean_written_text, evaluate_coding_agent_policy,
    is_terminal_state, redact_secrets, MAX_CONCURRENT_TASKS,
};
use jeo_bot_store::{CompleteTaskInput, NewTaskInput, StateDb, StoreError};
use jeo_bot_types::{
    redact_workspace_display, AccessMode, AgentRole, BotConfig, CliAgentKind, ConfirmCard,
    ConfirmKind, ExecutionMode, RequestOrigin, RouterProfile, TaskActivityEvent, TaskCounts,
    TaskExecutionOptions, TaskProgressSignal, TaskRecord, TaskState, ThinkingLevel,
};
use serde_json::json;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Dedicated interactive task executor pool size (default 8 workers).
pub const INTERACTIVE_EXECUTOR_WORKERS: usize = 8;
/// Dedicated automation/schedule executor pool size (default 4 workers).
pub const AUTOMATION_EXECUTOR_WORKERS: usize = 4;
const AUTOMATION_QUEUE_CAP: usize = 64;

/// Kind of the event that names why a task failed, `{"code": ..}`.
pub const TASK_FAILURE_EVENT: &str = "failure";
pub const DEFAULT_STALE_TASK_SECS: i64 = 120;
pub const TASK_LEASE_TTL_MS: i64 = 30_000;
const TASK_HEARTBEAT_INTERVAL_SECS: u64 = 10;
const IDLE_WAL_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(300);
/// How often a run looks whether another process has cancelled its task.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Why a task was cancelled that was still running when JeoBts had to stop. Nobody wanted it
/// to end, so a team run goes on with it after the next start.
pub const STOPPED_WITH_JEOBTS: &str = "cancelled because JeoBts was stopped";

pub const CONFIRM_OPT_PROCEED: &str = "Proceed as requested";
pub const CONFIRM_OPT_DRY_RUN: &str = "Run read-only / dry-run instead";
pub const CONFIRM_OPT_CANCEL: &str = "Cancel task";

#[derive(Debug, Clone, Default)]
pub struct SubmitTaskOptions {
    pub ask: AskOptions,
    pub mode: Option<ExecutionMode>,
    pub title: Option<String>,
    pub parent_task_id: Option<u64>,
    pub session_id: Option<String>,
    pub require_confirm: bool,
    pub http_origin: bool,
}

#[derive(Debug, Clone)]
pub struct ConfirmSpec {
    pub question: String,
    pub options: Vec<String>,
    pub card: ConfirmCard,
}

impl ConfirmSpec {
    /// For work that changes no files. There is nothing to try out about it: a dry run would
    /// only stand in for the answer.
    pub(crate) fn without_dry_run(mut self) -> Self {
        self.options.retain(|label| label != CONFIRM_OPT_DRY_RUN);
        self
    }

    /// Finish the card: say whether strangers wrote some of what the agent gets, and show the
    /// whole `prompt`, unless its one line on the card is all of it. The store keeps the prompt
    /// at the end of the question the same as the one that runs.
    pub(crate) fn with_prompt(mut self, prompt: &str, ask: &AskOptions) -> Self {
        let note = if ask.origin == RequestOrigin::Channel {
            Some(FROM_CHANNEL)
        } else {
            ask.after_channel_text.then_some(AFTER_CHANNEL_TEXT)
        };
        if let Some(note) = note {
            self.question += &format!("\n{note}");
            self.card.from_channel = true;
        }
        // The question of a risky task has no line about the task.
        if self.card.kind == ConfirmKind::Risky || self.card.title != prompt {
            self.question += &format!("\n\n{prompt}");
            self.card.shows_prompt = true;
        }
        self
    }
}

/// Said on a card about text from Slack or Discord.
const FROM_CHANNEL: &str = "Contains text from people in a Slack or Discord channel.";
/// The same when the owner wrote the text and strangers what came before it.
const AFTER_CHANNEL_TEXT: &str =
    "The conversation before it contains text from people in a Slack or Discord channel.";

/// Deterministic check for prompts that should pause in `NeedsConfirm` before executing.
/// Avoids false positives on benign informational questions.
pub fn detect_confirmation_requirement(
    bot: &BotConfig,
    prompt: &str,
    explicit_confirm: bool,
    dry_run: bool,
) -> Option<ConfirmSpec> {
    detect_confirmation_requirement_with_context(bot, prompt, explicit_confirm, dry_run, None)
}

impl BotOrchestrator {
    /// Resolve the effective coding CLI agent/model labels for HITL confirmation cards (N4),
    /// ensuring legacy non-CLI API providers stored on a coding bot are never displayed as if
    /// they would run coding tasks.
    pub(crate) fn resolve_effective_coding_card_labels(
        &self,
        bot: &BotConfig,
        ask: &AskOptions,
        prompt: &str,
    ) -> (Option<CliAgentKind>, Option<String>) {
        let explicit_agent = ask.agent.or(bot.agent).or_else(|| {
            bot.provider
                .as_deref()
                .and_then(CliAgentKind::from_provider_name)
        });
        let clean_model = coding_model(bot, ask);
        let mgr = jeo_bot_ai::AgentLoginManager::new(self.binary_overrides.clone());
        if let Ok((candidates, _)) = self.resolve_coding_agent_candidates(
            &mgr,
            explicit_agent,
            clean_model.as_deref(),
            ask.managed_account.as_deref(),
            bot.managed_account.as_deref(),
            ask.router_profile
                .unwrap_or(jeo_bot_types::RouterProfile::Coding),
            prompt,
            ask.claude_config_dir.as_deref(),
        ) {
            if let Some((agent, model)) = candidates.first() {
                let model_lbl = model.clone().or_else(|| {
                    jeo_bot_ai::default_route_for_provider(agent.provider_name()).map(|r| r.model)
                });
                return (Some(*agent), model_lbl);
            }
        }
        (explicit_agent, clean_model)
    }

    /// The card that the owner has to answer before `prompt` runs, if there is one. It binds
    /// the task: the role, the bot as it is now and, for coding, the agent, the model and the
    /// folder on the card are written into `ask` and `mode`, so that a bot that is edited while
    /// the card waits runs what was confirmed. `risk_text` is searched for risky commands.
    fn card_for(
        &self,
        bot: &BotConfig,
        (prompt, risk_text): (&str, &str),
        must_ask: bool,
        ask: &mut AskOptions,
        mode: &mut String,
    ) -> Option<ConfirmSpec> {
        let role = ask.role.or(bot.role).unwrap_or_default();
        let coding = (role == AgentRole::Coding).then(|| {
            let (agent, model) = self.resolve_effective_coding_card_labels(bot, ask, prompt);
            (agent, model, coding_folder(bot, ask))
        });
        let named = coding.as_ref().map(|(agent, model, folder)| {
            let words = agent_words(*agent, model.as_deref());
            (words, folder.to_string_lossy())
        });
        let mut spec = detect_confirmation_requirement_with_context(
            bot,
            risk_text,
            must_ask,
            ask.dry_run,
            named.as_ref().map(|(words, folder)| (&**words, &**folder)),
        )?;
        ask.role = Some(role);
        ask.confirmed_bot = Some(Box::new(bot.clone()));
        if let Some((agent, model, folder)) = coding {
            spec.card.agent = agent.map(|a| a.as_str().to_string());
            spec.card.model = model.clone();
            spec.card.folder = Some(redact_workspace_display(&folder.to_string_lossy()));
            ask.workspace_override = Some(std::fs::canonicalize(&folder).unwrap_or(folder));
            if let Some(agent) = agent {
                ask.agent = Some(agent);
                ask.provider = Some(jeo_bot_ai::ProviderKind::from_cli_agent(agent));
                ask.model = model.clone();
                ask.router_profile = None;
                *mode = ExecutionMode::agent(agent, model).to_string();
            }
        }
        let spec = spec.with_prompt(prompt, ask);
        ask.card = Some(spec.card.clone());
        Some(spec)
    }
}

/// Where a coding task of this bot changes files.
fn coding_folder(bot: &BotConfig, ask: &AskOptions) -> PathBuf {
    let own = || PathBuf::from(bot.coding_workspace.as_ref().unwrap_or(&bot.workspace));
    ask.workspace_override.clone().unwrap_or_else(own)
}

/// `coding` names who changes files, and in which folder.
fn detect_confirmation_requirement_with_context(
    bot: &BotConfig,
    prompt: &str,
    explicit_confirm: bool,
    dry_run: bool,
    coding: Option<(&str, &str)>,
) -> Option<ConfirmSpec> {
    let mut card = ConfirmCard {
        title: clamp_task_title(prompt),
        ..ConfirmCard::default()
    };
    if explicit_confirm {
        let question = if let Some((agent, folder)) = coding {
            // A dry run changes no files, so the card must not ask about them.
            card.kind = match dry_run {
                true => ConfirmKind::Run,
                false => ConfirmKind::Coding,
            };
            coding_question(&bot.slug, agent, folder, prompt)
        } else {
            format!("Confirm execution for @{}: {}", bot.slug, card.title)
        };
        return Some(ConfirmSpec {
            question,
            options: vec![
                CONFIRM_OPT_PROCEED.to_string(),
                CONFIRM_OPT_DRY_RUN.to_string(),
                CONFIRM_OPT_CANCEL.to_string(),
            ],
            card,
        });
    }
    if dry_run {
        return None;
    }
    let lower = prompt.to_ascii_lowercase();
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
    card.kind = ConfirmKind::Risky;
    card.risky = matched.map(|phrase| phrase.trim().to_string());
    let using = coding.map(|(agent, folder)| {
        let folder = redact_workspace_display(folder);
        format!(" using {agent} in workspace {folder}")
    });
    let using = using.unwrap_or_default();
    matched.map(|phrase| ConfirmSpec {
        question: format!(
            "High-impact action detected ('{phrase}') for @{}{using}. How should this task proceed?",
            bot.slug
        ),
        options: vec![
            CONFIRM_OPT_PROCEED.to_string(),
            CONFIRM_OPT_DRY_RUN.to_string(),
            CONFIRM_OPT_CANCEL.to_string(),
        ],
        card,
    })
}

/// Shared provider/model/mode normalization and Item 60 `N1` enforcement used by
/// both `TaskExecutor::submit_task` and `BotOrchestrator::submit_task_headless`.
pub(crate) fn ask_options_to_persisted(ask: &AskOptions) -> TaskExecutionOptions {
    TaskExecutionOptions {
        dry_run: ask.dry_run,
        timeout_secs: ask.timeout_secs,
        ask_timeout_secs: ask.ask_timeout_secs,
        claude_config_dir: ask.claude_config_dir.clone(),
        skills_dirs: ask
            .skills_dirs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        mock_replies: ask.mock_replies.clone(),
        agent: ask.agent,
        role: ask.role,
        managed_account: ask.managed_account.clone(),
        workspace_override: ask
            .workspace_override
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        confirm_owner: ask.confirm_owner,
        origin: (ask.origin != RequestOrigin::default()).then_some(ask.origin),
        after_run: ask.after_run.clone(),
        // Filled in by `StateDb::create_delegated_task`.
        delegation: None,
        card: ask.card.clone(),
        confirmed_bot: ask.confirmed_bot.clone(),
        after_channel_text: ask.after_channel_text,
    }
}

fn format_pinned_mode(provider: &str, model: Option<&str>) -> String {
    match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => format!("pinned:{provider}/{m}"),
        None => format!("pinned:{provider}"),
    }
}

pub(crate) fn resolve_task_target_and_mode(
    orch: &BotOrchestrator,
    bot: &BotConfig,
    ask: &mut AskOptions,
    explicit_mode: Option<&ExecutionMode>,
) -> Result<String, BotsError> {
    if let Some(mode) = explicit_mode {
        match mode {
            ExecutionMode::Auto => {
                ask.provider = None;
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
            ExecutionMode::Agent { agent, model } => {
                ask.agent = Some(*agent);
                ask.provider = Some(jeo_bot_ai::ProviderKind::from_cli_agent(*agent));
                ask.model = model.clone();
                ask.router_profile = None;
                ask.require_agent_login_even_in_dry_run = true;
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
            format_pinned_mode(&norm, model.as_deref())
        }
        Some(ExecutionMode::Agent { agent, model }) => {
            ExecutionMode::agent(*agent, model.clone()).to_string()
        }
        Some(ExecutionMode::Auto) | None => match effective_provider {
            Some(jeo_bot_ai::ProviderKind::Router) => {
                let prof = ask.router_profile.unwrap_or_default();
                format!("router:{prof}")
            }
            Some(p) => {
                let m = ask.model.as_deref().or(bot.model.as_deref());
                format_pinned_mode(p.as_str(), m)
            }
            None => {
                let prof = ask.router_profile.unwrap_or_default();
                // As in `complete_chat`: a file without a route in use names no AI.
                let routes = orch.home.load_router_config()?.map(|cfg| cfg.routes);
                if routes.is_some_and(|routes| routes.iter().any(|r| r.enabled)) {
                    format!("router:{prof}")
                } else {
                    "auto".to_string()
                }
            }
        },
    };
    Ok(mode_label)
}

/// Whether the policy wants the owner's OK before this request changes files.
fn coding_must_ask(
    bot: &BotConfig,
    ask: &AskOptions,
    http_origin: bool,
) -> Result<bool, BotsError> {
    if ask.role.or(bot.role) != Some(AgentRole::Coding) {
        return Ok(false);
    }
    let gate = evaluate_coding_agent_policy(
        Some(bot),
        AgentRole::Coding,
        ask.dry_run,
        ask.confirm_owner,
        http_origin,
        Some(&coding_folder(bot, ask)),
    )
    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
    Ok(gate.needs_confirm)
}

/// The title says when people in a channel wrote some of what the agent gets.
pub(crate) fn task_title(text: &str, ask: &AskOptions) -> String {
    let mark = ask.origin == RequestOrigin::Channel || ask.after_channel_text;
    clamp_task_title(&match mark {
        true => format!("[channel] {text}"),
        false => text.to_string(),
    })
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
    executor_dry_run: bool,
    worker_count: usize,
    in_flight: AtomicUsize,
    idle_poll_active: AtomicBool,
    pending_wake: AtomicBool,
    #[cfg(test)]
    claim_attempts: AtomicUsize,
    stale_task_secs: i64,
    recovery_interval: Duration,
    last_recovery: Mutex<Instant>,
    last_idle_checkpoint: Mutex<Instant>,
}

#[derive(Default)]
struct ExecutorState {
    runtime_opts: BTreeMap<u64, TaskRuntimeOptions>,
    cancelled: BTreeSet<u64>,
    paused: BTreeSet<u64>,
    /// Cancel tokens of the runs in this process.
    running: BTreeMap<u64, CancelToken>,
    #[cfg(test)]
    panic_tasks: BTreeSet<u64>,
}

type AutomationJob = Box<dyn FnOnce() + Send + 'static>;

/// Dedicated bounded worker pool for background automation/schedule execution so the
/// scheduler loop (`jbs-host-loops`) remains strictly enqueue-only and non-blocking.
pub struct AutomationExecutor {
    tx: Mutex<Option<mpsc::SyncSender<AutomationJob>>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl AutomationExecutor {
    pub fn start(worker_count: usize) -> Result<Self, std::io::Error> {
        let count = worker_count.clamp(1, 16);
        let (tx, rx) = mpsc::sync_channel::<AutomationJob>(AUTOMATION_QUEUE_CAP);
        let rx = Arc::new(Mutex::new(rx));
        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let rx_clone = Arc::clone(&rx);
            let h = thread::Builder::new()
                .name(format!("jeo-bot-auto-{idx}"))
                .spawn(move || loop {
                    let job = {
                        let guard = rx_clone.lock().unwrap_or_else(|e| e.into_inner());
                        guard.recv()
                    };
                    match job {
                        Ok(f) => {
                            let _ = catch_unwind(AssertUnwindSafe(f));
                        }
                        Err(_) => break,
                    }
                })?;
            workers.push(h);
        }
        Ok(Self {
            tx: Mutex::new(Some(tx)),
            workers: Mutex::new(workers),
        })
    }

    pub fn try_enqueue(&self, job: impl FnOnce() + Send + 'static) -> bool {
        let guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref tx) = *guard else {
            return false;
        };
        tx.try_send(Box::new(job)).is_ok()
    }

    pub fn shutdown_and_join(&self) {
        {
            let mut guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.take();
        }
        let handles: Vec<JoinHandle<()>> = {
            let mut w = self.workers.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *w)
        };
        for h in handles {
            let _ = h.join();
        }
    }
}

impl Drop for AutomationExecutor {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.tx.lock() {
            let _ = guard.take();
        }
    }
}

struct TaskLeaseGuard<'a> {
    db: &'a StateDb,
    key: String,
}

impl Drop for TaskLeaseGuard<'_> {
    fn drop(&mut self) {
        self.db.end_run_lease(&self.key);
    }
}

/// Registers the cancel token of a run while the run lasts.
struct RunningGuard<'a> {
    shared: &'a ExecutorShared,
    task_id: u64,
}

impl<'a> RunningGuard<'a> {
    fn new(shared: &'a ExecutorShared, task_id: u64, token: &CancelToken) -> Self {
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        // `cancel_task` may have come in between the claim and this line.
        if st.cancelled.contains(&task_id) {
            token.cancel();
        }
        st.running.insert(task_id, token.clone());
        Self { shared, task_id }
    }
}

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.running.remove(&self.task_id);
    }
}

struct InFlightGuard<'a>(&'a AtomicUsize);

impl<'a> InFlightGuard<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter)
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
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
        Self::start_with_options(orch, event_tx, false)
    }

    pub fn start_with_options(
        orch: BotOrchestrator,
        event_tx: Option<Sender<TaskActivityEvent>>,
        executor_dry_run: bool,
    ) -> Result<Self, BotsError> {
        Self::start_internal(
            orch,
            event_tx,
            executor_dry_run,
            INTERACTIVE_EXECUTOR_WORKERS,
            DEFAULT_STALE_TASK_SECS,
            Duration::from_secs(TASK_HEARTBEAT_INTERVAL_SECS),
        )
    }

    pub fn start_with_workers(
        orch: BotOrchestrator,
        event_tx: Option<Sender<TaskActivityEvent>>,
        executor_dry_run: bool,
        worker_count: usize,
    ) -> Result<Self, BotsError> {
        Self::start_internal(
            orch,
            event_tx,
            executor_dry_run,
            worker_count.clamp(1, 32),
            DEFAULT_STALE_TASK_SECS,
            Duration::from_secs(TASK_HEARTBEAT_INTERVAL_SECS),
        )
    }

    #[cfg(test)]
    pub fn start_with_recovery_for_test(
        orch: BotOrchestrator,
        event_tx: Option<Sender<TaskActivityEvent>>,
        executor_dry_run: bool,
        stale_task_secs: i64,
        recovery_interval: Duration,
    ) -> Result<Self, BotsError> {
        Self::start_internal(
            orch,
            event_tx,
            executor_dry_run,
            MAX_CONCURRENT_TASKS as usize,
            stale_task_secs,
            recovery_interval,
        )
    }

    fn start_internal(
        orch: BotOrchestrator,
        event_tx: Option<Sender<TaskActivityEvent>>,
        executor_dry_run: bool,
        worker_count: usize,
        stale_task_secs: i64,
        recovery_interval: Duration,
    ) -> Result<Self, BotsError> {
        orch.home.init()?;
        let db = orch.home.open_db()?;
        let recovered = db.recover_stale_running_tasks(std::process::id(), stale_task_secs)?;
        if let Some(ref tx) = event_tx {
            for task in recovered {
                let _ = tx.send(TaskActivityEvent::Failed(task));
            }
        }
        drop(db);
        let _ = orch.recover_orphan_room_handoffs();

        let shared = Arc::new(ExecutorShared {
            orch,
            event_tx: Mutex::new(event_tx),
            claim_gate: Mutex::new(()),
            state: Mutex::new(ExecutorState::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            owner_pid: std::process::id(),
            executor_dry_run,
            worker_count: worker_count.max(1),
            in_flight: AtomicUsize::new(0),
            idle_poll_active: AtomicBool::new(false),
            pending_wake: AtomicBool::new(false),
            #[cfg(test)]
            claim_attempts: AtomicUsize::new(0),
            stale_task_secs,
            recovery_interval,
            last_recovery: Mutex::new(Instant::now()),
            last_idle_checkpoint: Mutex::new(Instant::now()),
        });

        let mut workers = Vec::with_capacity(worker_count.max(1));
        for idx in 0..worker_count.max(1) {
            let shared_clone = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("jeo-bot-task-{idx}"))
                .spawn(move || worker_loop(shared_clone))?;
            workers.push(handle);
        }
        let coordinator = Arc::clone(&shared);
        workers.push(
            thread::Builder::new()
                .name("jeo-bot-team".to_string())
                .spawn(move || team_coordinator::run(&*coordinator))?,
        );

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

    /// Everything this executor runs is a dry run.
    pub(crate) fn is_dry_run(&self) -> bool {
        self.shared.executor_dry_run
    }

    pub fn submit_task(
        &self,
        bot_slug: &str,
        prompt: &str,
        opts: SubmitTaskOptions,
    ) -> Result<TaskRecord, BotsError> {
        let prompt = clean_written_text(prompt);
        let trimmed_prompt = prompt.trim();
        if trimmed_prompt.is_empty() {
            return Err(BotsError::InvalidArg("prompt cannot be empty".to_string()));
        }
        let bot = self.shared.orch.home.load_bot(bot_slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(bot_slug.to_string()));
        }

        let mut ask = opts.ask;
        let mut mode =
            resolve_task_target_and_mode(&self.shared.orch, &bot, &mut ask, opts.mode.as_ref())?;
        let (resolved_thinking, _source) = self
            .shared
            .orch
            .resolve_thinking_level(ask.thinking, &bot)?;
        ask.dry_run = ask.dry_run || self.shared.executor_dry_run;
        let must_ask = opts.require_confirm || coding_must_ask(&bot, &ask, opts.http_origin)?;
        let db = self.shared.orch.home.open_db()?;
        validate_same_bot_parent(&db, &bot.slug, opts.parent_task_id)?;
        let session_id = opts
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let place = ChatPlace {
            bot_slug: &bot.slug,
            parent: opts.parent_task_id,
            after_run: ask.after_run.as_deref(),
            session: session_id,
        };
        ask.after_channel_text |= place.has_channel_text(&db);
        let text = (trimmed_prompt, trimmed_prompt);
        let orch = &self.shared.orch;
        let confirm_spec = orch.card_for(&bot, text, must_ask, &mut ask, &mut mode);
        let title = task_title(opts.title.as_deref().unwrap_or(trimmed_prompt), &ask);
        let execution_options = ask_options_to_persisted(&ask);
        let new_input = NewTaskInput {
            bot_slug: bot.slug.clone(),
            title,
            prompt: trimmed_prompt.to_string(),
            mode,
            requested_thinking: resolved_thinking,
            parent_task_id: opts.parent_task_id,
            execution_options,
        };

        if let Some(sid) = session_id {
            let sess = db
                .get_session(sid)?
                .ok_or_else(|| BotsError::InvalidArg("session not found".to_string()))?;
            if sess.bot_slug != bot.slug {
                return Err(BotsError::InvalidArg(format!(
                    "session belongs to '@{}', not '@{}'",
                    sess.bot_slug, bot.slug
                )));
            }
            if !can_dispatch_in_session(sess.status) {
                return Err(BotsError::Store(StoreError::Conflict(format!(
                    "session '{}' is {}; only active sessions accept new tasks",
                    sess.id, sess.status
                ))));
            }
        }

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
                    db.create_task_needing_confirm_in_session(
                        new_input,
                        &spec.question,
                        &spec.options,
                        session_id,
                    )?,
                    true,
                ),
                None => (db.create_task_in_session(new_input, session_id)?, false),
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
            if !needs_confirm {
                self.shared.pending_wake.store(true, Ordering::Release);
            }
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
                        ask: reconstruct_ask_options_from_task(&updated),
                        confirmed: true,
                        confirmed_label: None,
                        require_confirm: false,
                    });
                entry.confirmed = true;
                entry.require_confirm = false;
                apply_confirm_choice(&mut entry.ask, choice_label.as_deref());
                entry.confirmed_label = choice_label;
                self.shared.pending_wake.store(true, Ordering::Release);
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
            if let Some(token) = st.running.get(&task_id) {
                token.cancel();
            }
        }
        self.emit(TaskActivityEvent::Cancelled(cancelled.clone()));
        self.shared.cv.notify_all();
        Ok(cancelled)
    }

    /// Apply a live recovery [`jeo_bot_agent::SteerCommand`] to a task.
    pub fn steer_task(
        &self,
        task_id: u64,
        cmd: &jeo_bot_agent::SteerCommand,
    ) -> Result<TaskRecord, BotsError> {
        use jeo_bot_agent::SteerCommand;
        match cmd {
            SteerCommand::Cancel => self.cancel_task(task_id, Some("cancelled via steer")),
            SteerCommand::ApplyOwnerDecision { choice_index, .. } => {
                self.confirm_task(task_id, *choice_index)
            }
            SteerCommand::Pause => {
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.insert(task_id);
                    st.runtime_opts.remove(&task_id);
                    if let Some(tok) = st.running.get(&task_id) {
                        tok.cancel();
                    }
                }
                let updated = db.pause_task_for_steer(task_id, "Task paused via steer")?;
                self.emit(TaskActivityEvent::Cancelled(updated.clone()));
                Ok(updated)
            }
            SteerCommand::Resume => {
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                }
                let updated = db.requeue_task_for_steer(
                    task_id,
                    None,
                    None,
                    None,
                    None,
                    "Task resumed via steer",
                )?;
                self.emit(TaskActivityEvent::Updated(updated.clone()));
                self.shared.pending_wake.store(true, Ordering::Release);
                self.shared.cv.notify_one();
                Ok(updated)
            }
            SteerCommand::SkipStep => {
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                    if let Some(tok) = st.running.get(&task_id) {
                        tok.cancel();
                    }
                }
                let updated = db.skip_task_for_steer(task_id, "Step skipped via steer")?;
                self.emit(TaskActivityEvent::Completed(updated.clone()));
                Ok(updated)
            }
            SteerCommand::Retry => {
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                }
                let updated = db.requeue_task_for_steer(
                    task_id,
                    None,
                    None,
                    None,
                    None,
                    "Task retried via steer",
                )?;
                self.emit(TaskActivityEvent::Updated(updated.clone()));
                self.shared.pending_wake.store(true, Ordering::Release);
                self.shared.cv.notify_one();
                Ok(updated)
            }
            SteerCommand::FallbackModel { model, provider } => {
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                }
                let new_model = model.as_deref().map(Some);
                let new_provider = provider.as_deref().map(Some);
                let note = format!(
                    "Task steered to fallback model {}",
                    model.as_deref().unwrap_or("default")
                );
                let updated =
                    db.requeue_task_for_steer(task_id, None, None, new_model, new_provider, &note)?;
                self.emit(TaskActivityEvent::Updated(updated.clone()));
                self.shared.pending_wake.store(true, Ordering::Release);
                self.shared.cv.notify_one();
                Ok(updated)
            }
            SteerCommand::FallbackTool { tool } => {
                let db = self.shared.orch.home.open_db()?;
                let existing = db
                    .get_task(task_id)?
                    .ok_or(BotsError::Store(StoreError::TaskNotFound(task_id)))?;
                let mut opts = existing.execution_options.clone();
                if let Some(ref t) = tool {
                    if t.eq_ignore_ascii_case("readonly") || t.eq_ignore_ascii_case("dry_run") {
                        opts.dry_run = true;
                    }
                }
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                }
                let updated = db.requeue_task_for_steer(
                    task_id,
                    Some(&opts),
                    None,
                    None,
                    None,
                    "Task steered to fallback tool",
                )?;
                self.emit(TaskActivityEvent::Updated(updated.clone()));
                self.shared.pending_wake.store(true, Ordering::Release);
                self.shared.cv.notify_one();
                Ok(updated)
            }
            SteerCommand::RerouteBot { bot_slug } => {
                let _ = self.shared.orch.home.load_bot(bot_slug)?;
                let db = self.shared.orch.home.open_db()?;
                {
                    let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.paused.remove(&task_id);
                    st.cancelled.remove(&task_id);
                    st.runtime_opts.remove(&task_id);
                }
                let note = format!("Task rerouted to @{bot_slug}");
                let updated =
                    db.requeue_task_for_steer(task_id, None, Some(bot_slug), None, None, &note)?;
                self.emit(TaskActivityEvent::Updated(updated.clone()));
                self.shared.pending_wake.store(true, Ordering::Release);
                self.shared.cv.notify_one();
                Ok(updated)
            }
        }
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

    pub fn in_flight_count(&self) -> usize {
        self.shared.in_flight.load(Ordering::SeqCst)
    }

    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
        self.shared.orch.wake_team();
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
        emit_shared(&self.shared, ev);
    }
}

impl Drop for TaskExecutor {
    fn drop(&mut self) {
        // Signal workers to exit without blocking interactive shutdown for up to 120s
        // on in-flight HTTP/CLI requests. Tests call `shutdown_and_join()` explicitly.
        self.shutdown();
    }
}

impl team_coordinator::Host for ExecutorShared {
    fn orch(&self) -> &BotOrchestrator {
        &self.orch
    }

    fn dry_run(&self) -> bool {
        self.executor_dry_run
    }

    fn stopping(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    fn free_slots(&self) -> usize {
        (MAX_CONCURRENT_TASKS as usize).saturating_sub(self.in_flight.load(Ordering::SeqCst))
    }

    fn announce(&self, ev: TaskActivityEvent) {
        if matches!(ev, TaskActivityEvent::Submitted(_)) {
            self.pending_wake.store(true, Ordering::Release);
            self.cv.notify_one();
        }
        emit_shared(self, ev);
    }
}

fn emit_shared(shared: &ExecutorShared, ev: TaskActivityEvent) {
    // A task of a team run moved, so the run may have a next step.
    if team_coordinator::concerns_team(&ev) {
        shared.orch.wake_team();
    }
    if let Ok(guard) = shared.event_tx.lock() {
        if let Some(ref tx) = *guard {
            let _ = tx.send(ev);
        }
    }
}

fn maybe_recover_stale_tasks(shared: &ExecutorShared) {
    let should_run = {
        let mut last = shared
            .last_recovery
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if last.elapsed() >= shared.recovery_interval {
            *last = Instant::now();
            true
        } else {
            false
        }
    };
    if !should_run {
        return;
    }
    let _ = shared.orch.recover_orphan_room_handoffs();
    let recovered = {
        let _gate = shared.claim_gate.lock().unwrap_or_else(|e| e.into_inner());
        match shared.orch.home.open_db() {
            Ok(db) => {
                let rec = db
                    .recover_stale_running_tasks(shared.owner_pid, shared.stale_task_secs)
                    .unwrap_or_default();
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let candidate_ids: Vec<u64> = st
                    .runtime_opts
                    .keys()
                    .chain(st.cancelled.iter())
                    .copied()
                    .collect();
                for tid in candidate_ids {
                    let should_prune = match db.get_task(tid) {
                        Ok(None) => true,
                        Ok(Some(t)) => is_terminal_state(t.state),
                        Err(_) => false,
                    };
                    if should_prune {
                        st.runtime_opts.remove(&tid);
                        st.cancelled.remove(&tid);
                    }
                }
                rec
            }
            Err(_) => Vec::new(),
        }
    };
    for task in recovered {
        emit_shared(shared, TaskActivityEvent::Failed(task));
    }
}

fn maybe_checkpoint_idle_wal(shared: &ExecutorShared) {
    let should_run = {
        let mut last = shared
            .last_idle_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if last.elapsed() >= IDLE_WAL_CHECKPOINT_INTERVAL {
            *last = Instant::now();
            true
        } else {
            false
        }
    };
    if !should_run {
        return;
    }
    if let Ok(db) = shared.orch.home.open_db() {
        let _ = db.try_checkpoint_truncate_idle();
    }
}

struct IdleLeaderGuard<'a>(&'a AtomicBool);

impl Drop for IdleLeaderGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn worker_loop(shared: Arc<ExecutorShared>) {
    const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(250);
    loop {
        if shared.shutdown.load(Ordering::SeqCst) {
            return;
        }
        maybe_recover_stale_tasks(&shared);

        let woken = shared.pending_wake.swap(false, Ordering::AcqRel);
        let mut leader_guard = None;
        let should_claim = if woken {
            true
        } else if shared
            .idle_poll_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            leader_guard = Some(IdleLeaderGuard(&shared.idle_poll_active));
            // Pure WAL read check when idle — avoids taking BEGIN IMMEDIATE write locks.
            shared
                .orch
                .home
                .open_db()
                .ok()
                .and_then(|db| db.has_queued_task().ok())
                .unwrap_or(false)
        } else {
            let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            if shared.pending_wake.load(Ordering::Acquire) {
                continue;
            }
            let _ = shared.cv.wait_timeout(guard, IDLE_POLL_INTERVAL);
            continue;
        };

        if !should_claim {
            if shared.in_flight.load(Ordering::SeqCst) == 0 {
                let _ = shared.orch.drain_deferred_p2_eval_if_idle(None);
                maybe_checkpoint_idle_wal(&shared);
            }
            let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            if shared.pending_wake.load(Ordering::Acquire) {
                continue;
            }
            let _ = shared.cv.wait_timeout(guard, IDLE_POLL_INTERVAL);
            drop(leader_guard);
            continue;
        }

        let claimed_with_opts = {
            let _gate = shared.claim_gate.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(test)]
            shared.claim_attempts.fetch_add(1, Ordering::Relaxed);
            let claimed = match shared.orch.home.open_db() {
                Ok(db) => db
                    .claim_next_queued_task_with_lease_limit(
                        shared.owner_pid,
                        TASK_LEASE_TTL_MS,
                        shared.executor_dry_run,
                        shared.worker_count as u32,
                    )
                    .ok()
                    .flatten()
                    .map(|task| (db, task)),
                Err(_) => None,
            };
            claimed.map(|(db, task)| {
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let pre_cancelled = st.cancelled.remove(&task.id);
                let rt = if pre_cancelled {
                    st.runtime_opts.remove(&task.id);
                    None
                } else {
                    st.runtime_opts.remove(&task.id)
                };
                (db, task, pre_cancelled, rt)
            })
        };

        let Some((db, task, pre_cancelled, runtime)) = claimed_with_opts else {
            if shared.in_flight.load(Ordering::SeqCst) == 0 {
                let _ = shared.orch.drain_deferred_p2_eval_if_idle(None);
                if leader_guard.is_some() {
                    maybe_checkpoint_idle_wal(&shared);
                }
            }
            let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            if shared.pending_wake.load(Ordering::Acquire) {
                continue;
            }
            let _ = shared.cv.wait_timeout(guard, IDLE_POLL_INTERVAL);
            drop(leader_guard);
            continue;
        };

        drop(leader_guard);
        if db.has_queued_task().unwrap_or(false) {
            shared.pending_wake.store(true, Ordering::Release);
            shared.cv.notify_one();
        }

        let task_id = task.id;
        // Lease was acquired atomically inside `claim_next_queued_task_with_lease`;
        // keep the guard outside `catch_unwind` so cleanup runs on every exit path.
        let _lease = TaskLeaseGuard {
            db: &db,
            key: format!("task-run:{task_id}"),
        };
        let _in_flight = InFlightGuard::new(&shared.in_flight);
        if pre_cancelled {
            if let Ok(c) = db.cancel_task(task_id, Some("cancelled before execution")) {
                emit_shared(&shared, TaskActivityEvent::Cancelled(c));
            }
            continue;
        }

        let res = catch_unwind(AssertUnwindSafe(|| {
            run_claimed_task(&shared, &db, task, runtime)
        }));
        if res.is_err() {
            let err_msg = "task worker panicked unexpectedly";
            fail_claimed_task(&shared, &db, task_id, "panic", err_msg, None);
            if let Ok(mut st) = shared.state.lock() {
                st.runtime_opts.remove(&task_id);
            }
        }
    }
}

fn reconstruct_ask_options_from_task(task: &TaskRecord) -> AskOptions {
    let mut fallback = AskOptions {
        dry_run: task.dry_run || task.execution_options.dry_run,
        thinking: Some(task.requested_thinking),
        timeout_secs: task.execution_options.timeout_secs,
        ask_timeout_secs: task.execution_options.ask_timeout_secs,
        claude_config_dir: task.execution_options.claude_config_dir.clone(),
        skills_dirs: task
            .execution_options
            .skills_dirs
            .iter()
            .map(PathBuf::from)
            .collect(),
        mock_replies: task.execution_options.mock_replies.clone(),
        agent: task.execution_options.agent,
        role: task.execution_options.role,
        managed_account: task.execution_options.managed_account.clone(),
        workspace_override: task
            .execution_options
            .workspace_override
            .as_deref()
            .map(PathBuf::from),
        confirm_owner: task.execution_options.confirm_owner,
        origin: task.execution_options.origin.unwrap_or_default(),
        after_run: task.execution_options.after_run.clone(),
        confirmed_bot: task.execution_options.confirmed_bot.clone(),
        after_channel_text: task.execution_options.after_channel_text,
        ..Default::default()
    };
    if !task.mode.trim().eq_ignore_ascii_case("auto") {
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
                ExecutionMode::Agent { agent, model } => {
                    fallback.agent = Some(agent);
                    fallback.provider = Some(jeo_bot_ai::ProviderKind::from_cli_agent(agent));
                    fallback.model = model;
                    fallback.require_agent_login_even_in_dry_run = true;
                }
            }
        }
    }
    // A card that leaves the agent open may still name the model, and no mode says that.
    if fallback.agent.is_none() && fallback.model.is_none() {
        let card = task.execution_options.card.as_ref();
        fallback.model = card.and_then(|card| card.model.clone());
    }
    apply_confirm_choice(&mut fallback, task.confirm_choice_label.as_deref());
    fallback
}

/// Put the owner's answer to a confirmation card into effect.
fn apply_confirm_choice(ask: &mut AskOptions, choice_label: Option<&str>) {
    match choice_label {
        Some(CONFIRM_OPT_PROCEED) => {
            ask.confirm_owner = true;
            // The owner has now approved this run, wherever it was submitted from. With the
            // flag still set the coding gate would ask for the same confirmation again.
            ask.http_origin = false;
        }
        Some(CONFIRM_OPT_DRY_RUN) => ask.dry_run = true,
        _ => {}
    }
}

/// Short, stable name of what went wrong, kept in the task's `failure` event. The text of an
/// error is for people; the team's coordinator decides by this name what to try next.
fn task_failure_code(err: &BotsError) -> String {
    match err {
        BotsError::Ai(AiError::Cli {
            message, retryable, ..
        }) => jeo_bot_ai::cli_failure_code(message, *retryable).to_string(),
        BotsError::Ai(e) => jeo_bot_ai::failure_code(e),
        BotsError::BotPaused(_) => "bot_paused".to_string(),
        BotsError::Store(StoreError::BotNotFound(_)) => "bot_missing".to_string(),
        // Settings, sign-ins and rights are checked before anything starts.
        BotsError::InvalidArg(_) | BotsError::Agent(AgentError::ToolDenied(..)) => {
            code::NOT_STARTED.to_string()
        }
        _ => "error".to_string(),
    }
}

/// End a claimed task as failed. The event comes first, so that a failed task never lacks
/// its code.
fn fail_claimed_task(
    shared: &ExecutorShared,
    db: &StateDb,
    task_id: u64,
    code: &str,
    message: &str,
    elapsed_ms: Option<u64>,
) {
    let payload = json!({ "code": code });
    let _ = db.append_task_event(task_id, TASK_FAILURE_EVENT, None, code, Some(&payload));
    let msg = redact_secrets(message).text;
    if let Ok(failed) = db.fail_task_with_code(task_id, &msg, Some(code), elapsed_ms) {
        emit_shared(shared, TaskActivityEvent::Failed(failed));
    }
}

/// Stale-task recovery took this task for dead.
fn recovery_gave_up(task: &TaskRecord) -> bool {
    task.state == TaskState::Failed && task.stage == "recovered"
}

/// The task is no longer ours: stop its run. Only a run that recovery gave up by mistake
/// may finish; `stopped_while_running` keeps its answer as an event.
fn cancel_unless_given_up(db: &StateDb, task_id: u64, cancel: &CancelToken) {
    let task = db.get_task(task_id).ok().flatten();
    if !task.is_some_and(|t| recovery_gave_up(&t)) {
        cancel.cancel();
    }
}

/// Whether the task left the `running` state while the provider was working, so that the
/// result must not be stored as the task's result.
fn stopped_while_running(
    shared: &ExecutorShared,
    db: &StateDb,
    task_id: u64,
    result: &Result<ChatResponse, BotsError>,
) -> bool {
    let cancelled_here = shared
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cancelled
        .remove(&task_id);
    let now = db.get_task(task_id).ok().flatten();
    // Stale-task recovery gave up on a run that was still alive. Failed stays failed, but
    // the answer was paid for and must not vanish.
    if let (Some(task), Ok(resp)) = (&now, result) {
        if recovery_gave_up(task) {
            let _ = db.append_task_event(
                task_id,
                "late_result",
                Some("recovered"),
                &resp.text,
                Some(&json!({
                    "provider": resp.provider.as_str(),
                    "model": resp.model,
                })),
            );
        }
    }
    cancelled_here || now.is_some_and(|t| t.state != TaskState::Running)
}

/// Ask again with the next higher thinking level. `None` keeps the first answer.
fn retry_with_more_thinking(
    shared: &ExecutorShared,
    db: &StateDb,
    task: &TaskRecord,
    bot: &BotConfig,
    ask: &AskOptions,
    first: &ChatResponse,
    started: Instant,
) -> Option<ChatResponse> {
    let current = first.thinking_level.unwrap_or(ThinkingLevel::Medium);
    let bumped = match current {
        ThinkingLevel::Off => ThinkingLevel::Low,
        ThinkingLevel::Low => ThinkingLevel::Medium,
        ThinkingLevel::Medium => ThinkingLevel::High,
        ThinkingLevel::High | ThinkingLevel::Max | ThinkingLevel::Auto => ThinkingLevel::Max,
    };
    let level = match bot.thinking {
        Some(cap) => jeo_bot_jev::cap_thinking_level(bumped, cap),
        None => bumped,
    };
    if level == current || ask.cancel.is_cancelled() {
        return None;
    }
    if !db.is_task_running_here(task.id).unwrap_or(false) {
        return None;
    }
    let mut retry = ask.clone();
    retry.thinking = Some(level);
    // Both answers together stay within the ask timeout.
    if let Some(total) = ask.ask_timeout_secs {
        let left = total.saturating_sub(started.elapsed().as_secs());
        if left == 0 {
            return None;
        }
        retry.ask_timeout_secs = Some(left);
    }
    let _guard = shared.orch.enter_interactive_turn_guard();
    shared.orch.ask(&task.bot_slug, &task.prompt, &retry).ok()
}

/// Whether the run may have changed files, so that running the prompt again could apply the
/// same change twice.
fn run_was_write_capable(bot: &BotConfig, ask: &AskOptions, resp: &ChatResponse) -> bool {
    ask.role.or(bot.role) == Some(AgentRole::Coding)
        || ask.router_profile == Some(RouterProfile::Coding)
        || (resp.provider.cli_agent().is_some() && bot.access_mode != AccessMode::Readonly)
}

/// Put a task that was already taken back into the inbox, with a card for the owner.
fn park(
    shared: &Arc<ExecutorShared>,
    db: &StateDb,
    task: &TaskRecord,
    card: ConfirmSpec,
    (ask, mode): (AskOptions, String),
    require_confirm: bool,
) {
    let bound = TaskExecutionOptions {
        delegation: task.execution_options.delegation.clone(),
        ..ask_options_to_persisted(&ask)
    };
    let gate = shared.claim_gate.lock().unwrap_or_else(|e| e.into_inner());
    let bound = Some((mode.as_str(), &bound));
    match db.request_task_confirmation(task.id, &card.question, &card.options, bound) {
        Ok(waiting) => {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.runtime_opts.insert(
                task.id,
                TaskRuntimeOptions {
                    ask,
                    confirmed: false,
                    confirmed_label: None,
                    require_confirm,
                },
            );
            drop(st);
            drop(gate);
            emit_shared(shared, TaskActivityEvent::NeedsConfirm(waiting));
        }
        // It was cancelled meanwhile.
        Err(StoreError::Conflict(_)) => {}
        Err(e) => {
            drop(gate);
            let message = redact_secrets(&e.to_string()).text;
            if let Ok(failed) = db.fail_task(task.id, &message, None) {
                emit_shared(shared, TaskActivityEvent::Failed(failed));
            }
        }
    }
}

fn run_claimed_task(
    shared: &Arc<ExecutorShared>,
    db: &StateDb,
    mut task: TaskRecord,
    runtime: Option<TaskRuntimeOptions>,
) {
    let task_id = task.id;
    // An older version may have stored characters that no card can show.
    task.prompt = clean_written_text(&task.prompt);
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
            let message = e.to_string();
            let code = task_failure_code(&e.into());
            fail_claimed_task(shared, db, task_id, &code, &message, None);
            return;
        }
    };

    let (mut ask_opts, already_confirmed, confirmed_label, require_confirm) = match runtime {
        // The card was answered, maybe in another process: the database knows, the options
        // kept in this process do not.
        Some(mut rt) if task.confirm_choice_index.is_some() => {
            apply_confirm_choice(&mut rt.ask, task.confirm_choice_label.as_deref());
            (rt.ask, true, task.confirm_choice_label.clone(), false)
        }
        Some(rt) => (rt.ask, rt.confirmed, rt.confirmed_label, rt.require_confirm),
        None => {
            let fallback = reconstruct_ask_options_from_task(&task);
            let confirmed = task.confirm_choice_index.is_some();
            (
                fallback,
                confirmed,
                task.confirm_choice_label.clone(),
                false,
            )
        }
    };
    let bot = match already_confirmed {
        true => ask_opts.bot_to_run(bot),
        false => bot,
    };
    // Enforce dry-run floor across both in-memory runtime opts and persisted/executor flags.
    ask_opts.dry_run = ask_opts.dry_run
        || task.dry_run
        || task.execution_options.dry_run
        || shared.executor_dry_run;

    if confirmed_label.as_deref() == Some(CONFIRM_OPT_CANCEL) {
        if let Ok(cancelled) = db.cancel_task(task_id, Some("cancelled via confirmation choice")) {
            emit_shared(shared, TaskActivityEvent::Cancelled(cancelled));
        }
        return;
    }

    let mut risk_text = Cow::Borrowed(task.prompt.as_str());
    if let Some(link) = &task.execution_options.delegation {
        // The owner may confirm a team task long after it was created, so the rights are
        // checked again right before it starts.
        match shared.orch.check_team_task(db, &task, link) {
            Ok(start) => {
                ask_opts.skip_memory_write = !start.save_to_memory;
                risk_text = Cow::Owned(start.risk_text);
            }
            Err(stop) => {
                fail_claimed_task(shared, db, task_id, stop.code, &stop.message, None);
                return;
            }
        }
    }

    if !already_confirmed {
        let text = (task.prompt.as_str(), &*risk_text);
        let mut mode = task.mode.clone();
        let card = (shared.orch).card_for(&bot, text, require_confirm, &mut ask_opts, &mut mode);
        if let Some(card) = card {
            park(shared, db, &task, card, (ask_opts, mode), require_confirm);
            return;
        }
    }

    if ask_opts.history.is_empty() {
        ask_opts.history = load_chat_history(db, &task);
    }

    // Enforce `timeout_secs` / `ask_timeout_secs` strictly via `ask_opts.ask_timeout_secs`
    // so `AskOptions::run_control` bounds the whole answer and releases the worker slot promptly.
    if let Some(secs) = ask_opts
        .ask_timeout_secs
        .or(ask_opts.timeout_secs)
        .or(task.execution_options.ask_timeout_secs)
        .or(task.execution_options.timeout_secs)
    {
        let clamped = secs.clamp(1, jeo_bot_ai::MAX_CLI_TIMEOUT_SECS);
        ask_opts.timeout_secs = Some(ask_opts.timeout_secs.unwrap_or(clamped).min(clamped));
        ask_opts.ask_timeout_secs = Some(clamped);
    }

    // A child token, so that cancelling this task does not stop other tasks that were
    // submitted with the same options.
    let cancel = ask_opts.cancel.child();
    ask_opts.cancel = cancel.clone();
    ask_opts.inside_task = true;
    let _running = RunningGuard::new(shared, task_id, &cancel);

    // Bridge progress signals AND send periodic lease/updated_at heartbeats safely
    // via `renew_task_lease_and_touch` (never stealing `in_proc_leases` ownership).
    let (prog_tx, prog_rx) = mpsc::channel::<TaskProgressSignal>();
    ask_opts.progress_tx = Some(prog_tx);

    let heartbeat = Duration::from_secs(TASK_HEARTBEAT_INTERVAL_SECS);
    let bridge_home = shared.orch.home.clone();
    let bridge_shared = Arc::clone(shared);
    let bridge_handle = thread::spawn(move || {
        let mut fallback_count = 0u32;
        let mut bdb_opt: Option<StateDb> = None;
        let mut last_renewal = Instant::now();
        loop {
            if bdb_opt.is_none() {
                match bridge_home.open_db() {
                    Ok(opened) => bdb_opt = Some(opened),
                    Err(_) => match prog_rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(_) => continue,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                }
            }
            match prog_rx.recv_timeout(CANCEL_POLL_INTERVAL) {
                Ok(sig) => {
                    let renew_res = bdb_opt
                        .as_ref()
                        .unwrap()
                        .renew_task_lease_and_touch(task_id, TASK_LEASE_TTL_MS);
                    match renew_res {
                        Ok(false) => {
                            cancel_unless_given_up(bdb_opt.as_ref().unwrap(), task_id, &cancel);
                            break;
                        }
                        Ok(true) => last_renewal = Instant::now(),
                        Err(_) => {
                            bdb_opt = None;
                            continue;
                        }
                    }
                    let bdb = bdb_opt.as_ref().unwrap();
                    let ev_opt = match sig {
                        TaskProgressSignal::Stage { stage, message } => bdb
                            .update_task_stage(task_id, &stage, None, None, "stage", &message, None)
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
                    let bdb = bdb_opt.as_ref().unwrap();
                    // Another process may have cancelled the task. Looking is a plain read;
                    // only the heartbeat takes the write lock.
                    let still_ours = if last_renewal.elapsed() >= heartbeat {
                        last_renewal = Instant::now();
                        bdb.renew_task_lease_and_touch(task_id, TASK_LEASE_TTL_MS)
                    } else {
                        bdb.is_task_running_here(task_id)
                    };
                    match still_ours {
                        Ok(false) => {
                            cancel_unless_given_up(bdb, task_id, &cancel);
                            break;
                        }
                        Ok(true) => {}
                        Err(_) => bdb_opt = None,
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    let start = Instant::now();
    let mut ask_result = {
        let _interactive_guard = shared.orch.enter_interactive_turn_guard();
        shared.orch.ask(&task.bot_slug, &task.prompt, &ask_opts)
    };
    if stopped_while_running(shared, db, task_id, &ask_result) {
        drop(ask_opts.progress_tx.take());
        let _ = bridge_handle.join();
        return;
    }
    // Optional idle-only JEV `evaluate-run` (P2, Use Case #5): strictly yields while any
    // interactive P0/P1 turn is active or holds the bulkhead.
    let mut eval_event_payload: Option<(String, serde_json::Value)> = None;
    if !ask_opts.dry_run {
        if let Ok(ref resp) = ask_result {
            match shared.orch.load_jev_config() {
                Ok(jev_cfg) => {
                    let eval_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::EvaluateRun);
                    if eval_mode != jeo_bot_types::JevRuntimeMode::Off {
                        let eval_start = Instant::now();
                        match shared.orch.run_idle_only_p2_eval_for_bot(
                            &task.bot_slug,
                            &format!("task-{task_id}"),
                            &task.prompt,
                            &resp.text,
                            true,
                            true,
                            None,
                        ) {
                            Ok(jeo_bot_jev::IdleP2EvalOutcome::YieldedBusy {
                                reason,
                                receipt_sha256,
                                ..
                            }) => {
                                eval_event_payload = Some((
                                    reason,
                                    json!({
                                        "status": "yielded_busy",
                                        "mode": eval_mode.as_str(),
                                        "receipt_sha256": receipt_sha256,
                                    }),
                                ));
                            }
                            Ok(jeo_bot_jev::IdleP2EvalOutcome::Evaluated(verdict)) => {
                                let eval_ms = eval_start.elapsed().as_millis() as u64;
                                if eval_mode == jeo_bot_types::JevRuntimeMode::Shadow {
                                    let jev_choice = match verdict.status {
                                        jeo_bot_jev::JevEvalStatus::Pass => "pass",
                                        jeo_bot_jev::JevEvalStatus::NeedsWork => "needs_work",
                                        jeo_bot_jev::JevEvalStatus::Fail => "fail",
                                    };
                                    if let Ok(kg) = shared.orch.open_kg() {
                                        let _ = kg.record_jev_shadow(
                                            &task.bot_slug,
                                            "evaluate_run",
                                            "accept",
                                            jev_choice,
                                            verdict.status == jeo_bot_jev::JevEvalStatus::Pass,
                                            0,
                                            eval_ms,
                                            verdict.min_score,
                                            verdict.tier.as_str(),
                                        );
                                    }
                                }
                                let mut verdict_payload = json!({
                                    "status": verdict.status,
                                    "mode": eval_mode.as_str(),
                                    "min_score": verdict.min_score,
                                    "fallback_used": verdict.fallback_used,
                                    "tier": verdict.tier.as_str(),
                                    "receipt_sha256": verdict.receipt_sha256,
                                });
                                let wants_retry = eval_mode
                                    != jeo_bot_types::JevRuntimeMode::Shadow
                                    && verdict.status == jeo_bot_jev::JevEvalStatus::NeedsWork
                                    && verdict.escalate_thinking;
                                if wants_retry && task.execution_options.delegation.is_some() {
                                    // Only the team's coordinator repeats team work.
                                    verdict_payload["retry"] = json!("skipped_team_task");
                                } else if wants_retry
                                    && run_was_write_capable(&bot, &ask_opts, resp)
                                {
                                    verdict_payload["retry"] = json!("skipped_write_capable");
                                } else if wants_retry {
                                    let retried = retry_with_more_thinking(
                                        shared, db, &task, &bot, &ask_opts, resp, start,
                                    );
                                    if let Some(retry_resp) = retried {
                                        verdict_payload["retry"] = json!("answer_replaced");
                                        verdict_payload["first_answer"] = json!(resp.text);
                                        ask_result = Ok(retry_resp);
                                    }
                                }
                                eval_event_payload =
                                    Some((verdict.summary.clone(), verdict_payload));
                            }
                            Err(_) => {}
                        }
                    }
                }
                Err(err) => {
                    eprintln!("warning: corrupt jev.json skipped during task evaluate_run: {err}");
                }
            }
        }
    }
    if let Some((msg, payload)) = eval_event_payload {
        let _ = db.update_task_stage(
            task_id,
            "verifying",
            None,
            None,
            "eval_run",
            &msg,
            Some(&payload),
        );
    }
    // Drop sender so the progress bridge thread drains and terminates before finalizing.
    drop(ask_opts.progress_tx.take());
    let _ = bridge_handle.join();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    if stopped_while_running(shared, db, task_id, &ask_result) {
        return;
    }

    match ask_result {
        Ok(resp) => {
            if resp.thinking_note.as_deref() == Some("needs_confirm") {
                // The bot may have become a coding bot since this task was sent.
                let bot = shared.orch.home.load_bot(&task.bot_slug).unwrap_or(bot);
                let text = (task.prompt.as_str(), task.prompt.as_str());
                let mut mode = task.mode.clone();
                let card = (shared.orch).card_for(&bot, text, true, &mut ask_opts, &mut mode);
                if let Some(card) = card {
                    park(shared, db, &task, card, (ask_opts, mode), true);
                }
                return;
            }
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
                result_text: clean_written_text(&resp.text),
            };
            let retry_backoffs_ms = [50u64, 150, 400];
            let mut attempt = 0usize;
            let complete_res = loop {
                match db.complete_task(task_id, input.clone()) {
                    Ok(done) => break Ok(done),
                    Err(e @ StoreError::Conflict(_)) => break Err(e),
                    Err(_) if attempt < retry_backoffs_ms.len() => {
                        thread::sleep(Duration::from_millis(retry_backoffs_ms[attempt]));
                        attempt += 1;
                    }
                    Err(e) => break Err(e),
                }
            };
            match complete_res {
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
        // The submitter used its own token instead of `cancel_task`.
        Err(BotsError::Ai(AiError::Cancelled { .. })) => {
            if let Ok(cancelled) = db.cancel_task(task_id, Some("cancelled by the submitter")) {
                emit_shared(shared, TaskActivityEvent::Cancelled(cancelled));
            }
        }
        Err(err) => {
            let code = task_failure_code(&err);
            fail_claimed_task(
                shared,
                db,
                task_id,
                &code,
                &err.to_string(),
                Some(elapsed_ms),
            );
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
        let prompt = clean_written_text(prompt);
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return Err(BotsError::InvalidArg("prompt cannot be empty".to_string()));
        }
        let bot = self.home.load_bot(bot_slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(bot_slug.to_string()));
        }
        let ask = &mut opts.ask;
        let mut mode = resolve_task_target_and_mode(self, &bot, ask, opts.mode.as_ref())?;
        let (resolved_thinking, _src) = self.resolve_thinking_level(ask.thinking, &bot)?;
        let must_ask = opts.require_confirm || coding_must_ask(&bot, ask, opts.http_origin)?;
        let db = self.home.open_db()?;
        validate_same_bot_parent(&db, &bot.slug, opts.parent_task_id)?;
        let session_id = opts
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let place = ChatPlace {
            bot_slug: &bot.slug,
            parent: opts.parent_task_id,
            after_run: ask.after_run.as_deref(),
            session: session_id,
        };
        ask.after_channel_text |= place.has_channel_text(&db);
        let confirm_spec = self.card_for(&bot, (trimmed, trimmed), must_ask, ask, &mut mode);
        let title = task_title(opts.title.as_deref().unwrap_or(trimmed), ask);
        let execution_options = ask_options_to_persisted(ask);
        let new_input = NewTaskInput {
            bot_slug: bot.slug.clone(),
            title,
            prompt: trimmed.to_string(),
            mode,
            requested_thinking: resolved_thinking,
            parent_task_id: opts.parent_task_id,
            execution_options,
        };
        if let Some(sid) = session_id {
            let sess = db
                .get_session(sid)?
                .ok_or_else(|| BotsError::InvalidArg("session not found".to_string()))?;
            if sess.bot_slug != bot.slug {
                return Err(BotsError::InvalidArg(format!(
                    "session belongs to '@{}', not '@{}'",
                    sess.bot_slug, bot.slug
                )));
            }
            if !can_dispatch_in_session(sess.status) {
                return Err(BotsError::Store(StoreError::Conflict(format!(
                    "session '{}' is {}; only active sessions accept new tasks",
                    sess.id, sess.status
                ))));
            }
        }
        let task = match confirm_spec {
            Some(spec) => db.create_task_needing_confirm_in_session(
                new_input,
                &spec.question,
                &spec.options,
                session_id,
            )?,
            None => db.create_task_in_session(new_input, session_id)?,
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
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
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
            t0.elapsed() < Duration::from_secs(10),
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
        // It says so itself, and no agent was asked.
        assert!(dry_done.result_text.unwrap().starts_with("[dry-run"));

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
                execution_options: TaskExecutionOptions::default(),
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

    #[test]
    fn persisted_dry_run_and_executor_dry_run_floor_block_real_provider() {
        let (dir, orch) = setup_orch("dryrun_floor");
        let ws = dir.join("ws");
        orch.create_bot(CreateBotParams {
            name: "LiveAnthropic".into(),
            slug: Some("live".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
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

        // 1. Headless dry-run task picked up by a non-dry-run executor MUST stay dry-run.
        let t1 = orch
            .submit_task_headless(
                "live",
                "check dry run persistence",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(t1.dry_run);

        // 2. Headless --require-confirm --dry-run + choice 0 (Proceed) MUST stay dry-run.
        let t2 = orch
            .submit_task_headless(
                "live",
                "confirm dry run task",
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
        assert!(t2.dry_run);
        assert_eq!(t2.state, TaskState::NeedsConfirm);
        orch.confirm_task_headless(t2.id, 0).unwrap();

        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();
        let d1 = wait_for_state(&orch, t1.id, TaskState::Done, Duration::from_secs(5));
        let d2 = wait_for_state(&orch, t2.id, TaskState::Done, Duration::from_secs(5));
        assert_eq!(d1.provider.as_deref(), Some("mock"));
        assert_eq!(d2.provider.as_deref(), Some("mock"));
        exec.shutdown_and_join();

        // 3. Dry-run executor claims ONLY persisted dry-run tasks and leaves live queued tasks untouched.
        let t3 = orch
            .submit_task_headless("live", "must stay queued", SubmitTaskOptions::default())
            .unwrap();
        assert!(!t3.dry_run);
        let t4 = orch
            .submit_task_headless(
                "live",
                "persisted dry run for dry executor",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(t4.dry_run);
        let exec_dry =
            TaskExecutor::start_with_options(BotOrchestrator::new(orch.home.clone()), None, true)
                .unwrap();
        let d4 = wait_for_state(&orch, t4.id, TaskState::Done, Duration::from_secs(5));
        assert_eq!(d4.provider.as_deref(), Some("mock"));
        thread::sleep(Duration::from_millis(200));
        let (t3_after, _) = orch.show_task(t3.id, 10).unwrap();
        assert_eq!(t3_after.state, TaskState::Queued);
        assert!(t3_after.provider.is_none());
        exec_dry.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dry_run_executor_never_claims_live_tasks_with_concurrent_live_executor() {
        let (dir, orch) = setup_orch("n1_concurrent");
        let mut ids = Vec::new();
        for i in 0..20 {
            let mut mock = BTreeMap::new();
            mock.insert("sec".into(), format!("live-{i}"));
            let t = orch
                .submit_task_headless(
                    "sec",
                    &format!("live task {i}"),
                    SubmitTaskOptions {
                        ask: AskOptions {
                            dry_run: false,
                            mock_replies: mock,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap();
            assert!(!t.dry_run);
            ids.push(t.id);
        }

        let (dry_tx, dry_rx) = mpsc::channel();
        let (live_tx, live_rx) = mpsc::channel();
        let exec_dry = TaskExecutor::start_with_options(
            BotOrchestrator::new(orch.home.clone()),
            Some(dry_tx),
            true,
        )
        .unwrap();
        let exec_live = TaskExecutor::start_with_options(
            BotOrchestrator::new(orch.home.clone()),
            Some(live_tx),
            false,
        )
        .unwrap();

        for id in ids {
            let done = wait_for_state(&orch, id, TaskState::Done, Duration::from_secs(10));
            assert_eq!(done.state, TaskState::Done);
        }

        exec_dry.shutdown_and_join();
        exec_live.shutdown_and_join();

        let dry_claims = dry_rx
            .try_iter()
            .filter(|ev| {
                matches!(
                    ev,
                    TaskActivityEvent::Updated(_)
                        | TaskActivityEvent::Completed(_)
                        | TaskActivityEvent::Failed(_)
                )
            })
            .count();
        let live_completed = live_rx
            .try_iter()
            .filter(|ev| matches!(ev, TaskActivityEvent::Completed(_)))
            .count();
        assert_eq!(dry_claims, 0, "dry-run executor must claim 0 live tasks");
        assert_eq!(live_completed, 20);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn in_flight_count_excludes_other_process_running_tasks() {
        let (dir, orch) = setup_orch("n6_inflight");
        let db = orch.home.open_db().unwrap();
        let other = db
            .create_task(NewTaskInput {
                bot_slug: "sec".into(),
                title: "other proc task".into(),
                prompt: "running elsewhere".into(),
                mode: "auto".into(),
                requested_thinking: ThinkingLevel::Auto,
                parent_task_id: None,
                execution_options: TaskExecutionOptions::default(),
            })
            .unwrap();
        #[cfg(unix)]
        let mut live_child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        #[cfg(unix)]
        let other_pid = live_child.id();
        #[cfg(not(unix))]
        let other_pid = 999_999u32;
        assert!(db
            .claim_task_running(other.id, other_pid)
            .unwrap()
            .is_some());
        assert!(db
            .try_acquire_lease(&format!("task-run:{}", other.id), 60_000)
            .unwrap());
        drop(db);

        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();
        assert_eq!(exec.counts().unwrap().running, 1);
        assert_eq!(exec.in_flight_count(), 0);
        exec.shutdown_and_join();

        let db = orch.home.open_db().unwrap();
        let _ = db.release_lease(&format!("task-run:{}", other.id));
        #[cfg(unix)]
        {
            let _ = live_child.kill();
            let _ = live_child.wait();
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dual_executor_startup_never_false_fails_claimed_tasks() {
        let (dir, orch) = setup_orch("dual_exec");
        let exec_a = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();
        let mut ids = Vec::new();
        for i in 0..8 {
            let mut mock = BTreeMap::new();
            mock.insert("sec".into(), format!("ok-{i}"));
            let t = exec_a
                .submit_task(
                    "sec",
                    &format!("concurrent startup {i}"),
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
            ids.push(t.id);
        }
        // Repeatedly start a second executor running startup stale recovery concurrently.
        for _ in 0..5 {
            let exec_b =
                TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();
            exec_b.shutdown_and_join();
        }
        for id in ids {
            let done = wait_for_state(&orch, id, TaskState::Done, Duration::from_secs(5));
            assert_eq!(done.state, TaskState::Done);
        }
        exec_a.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parent_history_chain_walks_all_turns_and_handles_cycles() {
        let (dir, orch) = setup_orch("chain_hist");
        let exec = TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).unwrap();

        let mut m1 = BTreeMap::new();
        m1.insert("sec".into(), "answer-alpha".into());
        let t1 = exec
            .submit_task(
                "sec",
                "alpha",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: m1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        wait_for_state(&orch, t1.id, TaskState::Done, Duration::from_secs(5));

        let mut m2 = BTreeMap::new();
        m2.insert("sec".into(), "answer-beta".into());
        let t2 = exec
            .submit_task(
                "sec",
                "beta",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        mock_replies: m2,
                        ..Default::default()
                    },
                    parent_task_id: Some(t1.id),
                    ..Default::default()
                },
            )
            .unwrap();
        wait_for_state(&orch, t2.id, TaskState::Done, Duration::from_secs(5));

        let db = orch.home.open_db().unwrap();
        // What a follow-up to the second turn would see.
        let follow_up = TaskRecord {
            id: t2.id + 1,
            parent_task_id: Some(t2.id),
            ..db.get_task(t2.id).unwrap().unwrap()
        };
        let hist = load_chat_history(&db, &follow_up);
        let contents: Vec<(&str, &str)> = hist
            .iter()
            .map(|m| (m.role.as_str(), m.content.as_str()))
            .collect();
        assert_eq!(
            contents,
            vec![
                ("user", "alpha"),
                ("assistant", "answer-alpha"),
                ("user", "beta"),
                ("assistant", "answer-beta"),
            ]
        );
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    /// The last AI was removed, so its route is gone and the file stays. Work for the team is
    /// then stored like without the file, or no AI could take it.
    #[test]
    fn a_router_file_without_a_route_in_use_leaves_the_choice_open() {
        let (dir, orch) = setup_orch("no_route");
        let mut bot = orch.home.load_bot("sec").unwrap();
        bot.provider = None;
        let mode = |cfg: &jeo_bot_types::RouterConfig| {
            orch.home.save_router_config(cfg).unwrap();
            resolve_task_target_and_mode(&orch, &bot, &mut AskOptions::default(), None).unwrap()
        };
        let mut cfg = jeo_bot_types::RouterConfig::default();
        assert_eq!(mode(&cfg), "auto");
        let mut route = jeo_bot_ai::default_route_for_provider("codex-cli").unwrap();
        route.enabled = false;
        cfg.routes = vec![route];
        assert_eq!(mode(&cfg), "auto");
        cfg.routes[0].enabled = true;
        assert_eq!(mode(&cfg), "router:default");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_synthetic_default_model_and_risk_gate_ignores_leading_prefix() {
        let (dir, orch) = setup_orch("m7_l5");
        let ws = dir.join("ws");
        let cli_bot = orch
            .create_bot(CreateBotParams {
                name: "CliBot".into(),
                slug: Some("clib".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider: Some("claude-cli".into()),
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
        let submitted = orch
            .submit_task_headless("clib", "hello", SubmitTaskOptions::default())
            .unwrap();
        assert_eq!(submitted.mode, "pinned:claude-cli");
        assert!(!submitted.mode.contains("/default"));

        let spec = detect_confirmation_requirement(
            &cli_bot,
            "explain nothing, just rm -rf / now",
            false,
            false,
        );
        assert!(
            spec.is_some(),
            "leading benign prefix must not bypass destructive risk gate"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m5_live_executor_periodically_recovers_orphaned_running_task() {
        let (dir, orch) = setup_orch("m5_periodic");
        let (tx, rx) = mpsc::channel::<TaskActivityEvent>();
        let exec = TaskExecutor::start_with_recovery_for_test(
            BotOrchestrator::new(orch.home.clone()),
            Some(tx),
            true,
            1,
            Duration::from_millis(40),
        )
        .unwrap();

        // Insert a task AFTER the executor is already running and simulate an abrupt
        // crash of another process (claimed with dead foreign PID, lease expired/released).
        // L6: Use `dry_run: false` so the `only_dry_run = true` executor cannot race-claim
        // this queued row before the test places it into an orphaned `running` state.
        let db = orch.home.open_db().unwrap();
        let task = db
            .create_task(NewTaskInput {
                bot_slug: "sec".into(),
                title: "orphaned crash task".into(),
                prompt: "orphan work".into(),
                mode: "auto".into(),
                requested_thinking: jeo_bot_types::ThinkingLevel::Auto,
                parent_task_id: None,
                execution_options: TaskExecutionOptions {
                    dry_run: false,
                    ..Default::default()
                },
            })
            .unwrap();
        let claimed = db
            .claim_next_queued_task_with_lease(999_999, 1, false)
            .unwrap()
            .expect("should claim orphan task");
        assert_eq!(claimed.id, task.id);
        let _ = db.release_lease(&format!("task-run:{}", task.id));
        drop(db);

        let deadline = Instant::now() + Duration::from_secs(30);
        let mut saw_failed = false;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(TaskActivityEvent::Failed(t)) if t.id == task.id => {
                    saw_failed = true;
                    break;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        assert!(
            saw_failed,
            "running executor must periodically recover orphaned running task"
        );
        let db = orch.home.open_db().unwrap();
        let after = db.get_task(task.id).unwrap().unwrap();
        assert_eq!(after.state, TaskState::Failed);
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn n4_coding_approval_card_resolves_effective_cli_agent_not_legacy_api_provider() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-n4-card-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();

        let stub_claude = dir.join("claude");
        fs::write(
            &stub_claude,
            "#!/bin/sh\nif [ \"$1\" = \"auth\" ]; then echo '{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}'; exit 0; fi\nif [ \"$1\" = \"--version\" ]; then echo '2.0.0'; exit 0; fi\necho 'ok'\n",
        )
        .unwrap();
        fs::set_permissions(&stub_claude, fs::Permissions::from_mode(0o755)).unwrap();
        let mut bins = jeo_bot_ai::AgentBinaryOverrides::default();
        for k in jeo_bot_types::CliAgentKind::ALL {
            bins.bins.insert(
                k,
                dir.join(format!("missing-{}", k.as_str()))
                    .to_string_lossy()
                    .to_string(),
            );
        }
        bins.bins.insert(
            jeo_bot_types::CliAgentKind::Claude,
            stub_claude.to_string_lossy().to_string(),
        );

        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins);
        orch.create_bot(crate::CreateBotParams {
            name: "Coder".into(),
            slug: Some("coder".into()),
            description: None,
            access_mode: AccessMode::WorktreeWrite,
            workspace: ws.clone(),
            model: None,
            provider: None,
            agent: None,
            role: Some(AgentRole::Coding),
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
        // Inject legacy non-CLI provider directly on disk.
        let mut legacy = home.load_bot("coder").unwrap();
        legacy.provider = Some("openai".into());
        legacy.model = Some("gpt-4.1".into());
        legacy.agent = None;
        home.save_bot(&legacy).unwrap();

        let rec = orch
            .submit_task_headless(
                "coder",
                "fix compile error",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: false,
                        role: Some(AgentRole::Coding),
                        ..Default::default()
                    },
                    require_confirm: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let q = rec.confirm_question.unwrap_or_default();
        assert!(
            q.contains("claude/"),
            "expected effective claude agent in card: {q}"
        );
        assert!(
            !q.contains("openai"),
            "legacy api provider leaked in card: {q}"
        );
        assert!(
            !q.contains("gpt-4.1"),
            "legacy api model leaked in card: {q}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn idle_executor_does_not_contend_on_write_lock() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-tasks-idle-no-write-lock-{}",
            random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let home = BotHome::new(dir.clone());
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let exec = TaskExecutor::start_with_options(orch, None, true).unwrap();

        // Hold an exclusive SQLite write lock across >2 idle poll intervals (250ms each).
        let writer = home.open_db().unwrap();
        writer
            .with_savepoint("sp_hold_idle_lock", |_conn| {
                thread::sleep(Duration::from_millis(650));
                assert_eq!(exec.in_flight_count(), 0);
                assert_eq!(
                    exec.shared.claim_attempts.load(Ordering::Relaxed),
                    0,
                    "idle executor must not attempt write-lock task claims"
                );
                Ok(())
            })
            .expect("idle executor must not contend on write lock");
        drop(writer);

        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_task_skips_p2_eval_and_stops_heartbeat_renewal() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-tasks-cancel-p2-{}",
            random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "ops".into(),
            slug: Some("ops".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Low),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let db = home.open_db().unwrap();
        let task = db
            .create_task(NewTaskInput {
                bot_slug: "ops".into(),
                title: "cancel me".into(),
                prompt: "work".into(),
                mode: "router:default".into(),
                requested_thinking: ThinkingLevel::Low,
                parent_task_id: None,
                execution_options: TaskExecutionOptions {
                    dry_run: true,
                    ..Default::default()
                },
            })
            .unwrap();
        let claimed = db
            .claim_next_queued_task_with_lease(std::process::id(), 60_000, true)
            .unwrap()
            .unwrap();
        assert_eq!(claimed.id, task.id);

        // Cancel the task while running: lease must be deleted and renew must return false.
        let cancelled = db.cancel_task(task.id, Some("stop now")).unwrap();
        assert_eq!(cancelled.state, TaskState::Cancelled);
        assert!(!db.renew_task_lease_and_touch(task.id, 60_000).unwrap());

        // run_claimed_task must return without running P2 eval or overwriting Cancelled state.
        let shared = Arc::new(ExecutorShared {
            orch,
            event_tx: Mutex::new(None),
            claim_gate: Mutex::new(()),
            state: Mutex::new(ExecutorState::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            owner_pid: std::process::id(),
            executor_dry_run: true,
            worker_count: MAX_CONCURRENT_TASKS as usize,
            in_flight: AtomicUsize::new(0),
            idle_poll_active: AtomicBool::new(false),
            pending_wake: AtomicBool::new(false),
            claim_attempts: AtomicUsize::new(0),
            stale_task_secs: DEFAULT_STALE_TASK_SECS,
            recovery_interval: Duration::from_secs(10),
            last_recovery: Mutex::new(Instant::now()),
            last_idle_checkpoint: Mutex::new(Instant::now()),
        });
        run_claimed_task(&shared, &db, claimed, None);
        let after = db.get_task(task.id).unwrap().unwrap();
        assert_eq!(after.state, TaskState::Cancelled);
        let events = db.list_task_events(task.id, 0, 50).unwrap();
        assert!(
            !events.iter().any(|e| e.event_kind == "eval_run"),
            "cancelled task must skip P2 eval: {events:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn coding_needs_confirm_response_transitions_task_to_needs_confirm_not_done() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-tasks-coding-confirm-{}",
            random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let bin_dir = dir.join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let mock_codex = bin_dir.join("codex");
        fs::write(
            &mock_codex,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'codex 1.0'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Logged in using ChatGPT'; exit 0; fi\necho '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"ok\"}}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&mock_codex, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                jeo_bot_types::CliAgentKind::Codex,
                mock_codex.to_string_lossy(),
            ),
        );
        orch.create_bot(CreateBotParams {
            name: "coder".into(),
            slug: Some("coder".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws.clone(),
            model: None,
            provider: Some("codex-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Codex),
            role: Some(AgentRole::Coding),
            orca_account: None,
            managed_account: None,
            coding_workspace: Some(ws.to_string_lossy().to_string()),
            thinking: Some(ThinkingLevel::Low),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let (tx, rx) = mpsc::channel();
        let db = home.open_db().unwrap();
        let task = db
            .create_task(NewTaskInput {
                bot_slug: "coder".into(),
                title: "edit code".into(),
                prompt: "modify main.rs".into(),
                mode: "auto".into(),
                requested_thinking: ThinkingLevel::Low,
                parent_task_id: None,
                execution_options: TaskExecutionOptions {
                    dry_run: false,
                    confirm_owner: false,
                    role: Some(AgentRole::Coding),
                    agent: Some(jeo_bot_types::CliAgentKind::Codex),
                    ..Default::default()
                },
            })
            .unwrap();
        let claimed = db
            .claim_next_queued_task_with_lease(std::process::id(), 60_000, false)
            .unwrap()
            .unwrap();
        let shared = Arc::new(ExecutorShared {
            orch,
            event_tx: Mutex::new(Some(tx)),
            claim_gate: Mutex::new(()),
            state: Mutex::new(ExecutorState::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            owner_pid: std::process::id(),
            executor_dry_run: false,
            worker_count: MAX_CONCURRENT_TASKS as usize,
            in_flight: AtomicUsize::new(0),
            idle_poll_active: AtomicBool::new(false),
            pending_wake: AtomicBool::new(false),
            claim_attempts: AtomicUsize::new(0),
            stale_task_secs: DEFAULT_STALE_TASK_SECS,
            recovery_interval: Duration::from_secs(10),
            last_recovery: Mutex::new(Instant::now()),
            last_idle_checkpoint: Mutex::new(Instant::now()),
        });
        // Mark runtime confirmed=true so it skips the pre-ask card and hits ask()'s http_origin/needs_confirm path.
        let rt = TaskRuntimeOptions {
            ask: AskOptions {
                dry_run: false,
                confirm_owner: false,
                http_origin: true,
                role: Some(AgentRole::Coding),
                agent: Some(jeo_bot_types::CliAgentKind::Codex),
                workspace_override: Some(ws),
                ..Default::default()
            },
            confirmed: true,
            confirmed_label: None,
            require_confirm: false,
        };
        run_claimed_task(&shared, &db, claimed, Some(rt));
        let after = db.get_task(task.id).unwrap().unwrap();
        assert_eq!(
            after.state,
            TaskState::NeedsConfirm,
            "expected NeedsConfirm, got {:?}",
            after.state
        );
        let mut saw_needs_confirm = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, TaskActivityEvent::NeedsConfirm(t) if t.id == task.id) {
                saw_needs_confirm = true;
            }
        }
        assert!(
            saw_needs_confirm,
            "expected TaskActivityEvent::NeedsConfirm"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn cancel_during_eval_skips_escalation_retry() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-tasks-cancel-eval-retry-{}",
            random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let calls_file = dir.join("cli-calls.log");
        let mock_claude = dir.join("mock-claude");
        fs::write(
            &mock_claude,
            format!(
                "#!/bin/sh\n\
if [ \"$1\" = \"--version\" ]; then echo 'claude 1.0'; exit 0; fi\n\
if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then echo '{{\"loggedIn\":true,\"authMethod\":\"oauth\"}}'; exit 0; fi\n\
echo CALL >> '{}'\n\
echo '{{\"result\":\"first draft answer\"}}'\n",
                calls_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock_claude, fs::Permissions::from_mode(0o755)).unwrap();

        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                jeo_bot_types::CliAgentKind::Claude,
                mock_claude.to_string_lossy(),
            ),
        );
        orch.create_bot(CreateBotParams {
            name: "EvalBot".into(),
            slug: Some("evalbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("claude-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Claude),
            role: Some(AgentRole::Chat),
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::High),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let db = home.open_db().unwrap();
        let task = db
            .create_task(NewTaskInput {
                bot_slug: "evalbot".into(),
                title: "eval cancel".into(),
                prompt: "draft response".into(),
                mode: "claude-cli".into(),
                requested_thinking: ThinkingLevel::Low,
                parent_task_id: None,
                execution_options: TaskExecutionOptions {
                    dry_run: false,
                    ..Default::default()
                },
            })
            .unwrap();
        let claimed = db
            .claim_next_queued_task_with_lease(std::process::id(), 60_000, false)
            .unwrap()
            .unwrap();

        let shared = Arc::new(ExecutorShared {
            orch: BotOrchestrator::new(home.clone()).with_binary_overrides(
                jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                    jeo_bot_types::CliAgentKind::Claude,
                    mock_claude.to_string_lossy(),
                ),
            ),
            event_tx: Mutex::new(None),
            claim_gate: Mutex::new(()),
            state: Mutex::new(ExecutorState::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            owner_pid: std::process::id(),
            executor_dry_run: false,
            worker_count: MAX_CONCURRENT_TASKS as usize,
            in_flight: AtomicUsize::new(0),
            idle_poll_active: AtomicBool::new(false),
            pending_wake: AtomicBool::new(false),
            claim_attempts: AtomicUsize::new(0),
            stale_task_secs: DEFAULT_STALE_TASK_SECS,
            recovery_interval: Duration::from_secs(10),
            last_recovery: Mutex::new(Instant::now()),
            last_idle_checkpoint: Mutex::new(Instant::now()),
        });

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let jev_addr = listener.local_addr().unwrap();
        let db_jev = home.open_db().unwrap();
        let shared_jev = Arc::clone(&shared);
        let task_id = task.id;
        let jev_handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            // Cancel the task right inside the P2 evaluate-run call.
            shared_jev
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cancelled
                .insert(task_id);
            let _ = db_jev.cancel_task(task_id, Some("cancelled during eval"));
            let body = serde_json::json!({
                "model": "test-gateway",
                "usage": {"input_tokens": 1, "output_tokens": 1},
                "answers": {
                    "goal_completed": {"type": "noul", "noul": 0.65},
                    "verification_passed": {"type": "noul", "noul": 0.65},
                    "tool_efficiency_and_safety": {"type": "noul", "noul": 0.65},
                    "no_regression": {"type": "noul", "noul": 0.65}
                },
                "latency_ms": 1
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        });

        let jev_cfg = jeo_bot_types::JevConfigFile {
            mode: jeo_bot_types::JevRuntimeMode::Advisory,
            qev_gateway_url: format!("http://{jev_addr}/v1/systemone"),
            ..Default::default()
        };
        orch.save_jev_config(&jev_cfg).unwrap();

        let rt = TaskRuntimeOptions {
            ask: AskOptions {
                dry_run: false,
                thinking: Some(ThinkingLevel::Low),
                ..Default::default()
            },
            confirmed: true,
            confirmed_label: None,
            require_confirm: false,
        };
        run_claimed_task(&shared, &db, claimed, Some(rt));
        jev_handle.join().unwrap();

        let calls = fs::read_to_string(&calls_file).unwrap_or_default();
        assert_eq!(
            calls.lines().count(),
            1,
            "escalation retry ask() must be skipped when task was cancelled during P2 eval: {calls:?}"
        );
        assert_eq!(
            db.get_task(task_id).unwrap().unwrap().state,
            TaskState::Cancelled
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, unix))]
pub(crate) mod run_tests;
