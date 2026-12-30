//! One task of a team run: who may run it, how it is created, and what its end means for the
//! item it worked on. The order of steps is decided in `team_run`.

use crate::chat_history::{recent_context, ChatContext};
use crate::tasks::{
    ask_options_to_persisted, detect_confirmation_requirement, resolve_task_target_and_mode,
    task_title, ConfirmSpec, CONFIRM_OPT_CANCEL, CONFIRM_OPT_DRY_RUN, CONFIRM_OPT_PROCEED,
    STOPPED_WITH_JEOBTS, TASK_FAILURE_EVENT,
};
use crate::team_coding::{agent_words, coding_question, CodingChoice};
use crate::team_run::{RunFacts, Visit};
use crate::team_text::{self, answer_problem, code, reason};
use crate::{AskOptions, BotOrchestrator, BotsError};
use jeo_bot_agent::worker_router::{
    is_calibrated_tier, stricter_config, RoutePick, RouteTarget, AUTO_LANE,
};
use jeo_bot_ai::{CLI_LIMIT, CLI_LOGIN};
use jeo_bot_policy::{clamp_task_title, decide_delegation, validate_coding_workspace_path};
use jeo_bot_store::{DelegatedTaskLink, NewTaskInput, StateDb, StoreError};
use jeo_bot_types::{
    parse_execution_mode, redact_workspace_display, Acceptance, AccessMode, AgentRole,
    AttemptOutcome, BotConfig, ConfirmCard, ConfirmKind, DelegationItem, DelegationOrigin,
    DelegationProvenance, DelegationRun, DelegationTaskKind, ExecutionMode, RequestOrigin,
    RouteReason, TaskActivityEvent, TaskRecord, TaskState, TeamWorker,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How long new items stay away from a login after trouble with the service, and after the
/// login itself was refused.
const COOL_SERVICE_SECS: i64 = 60;
const COOL_LOGIN_SECS: i64 = 300;
const TASK_EVENTS: usize = 1_000;

/// A team task that may start now.
pub(crate) struct TeamTaskStart {
    /// The answer may go into the bot's long-term memory.
    pub(crate) save_to_memory: bool,
    /// The text to scan for high-impact actions.
    pub(crate) risk_text: String,
}

/// A team task that must not start any more.
pub(crate) struct TeamTaskStop {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

/// What to scan for high-impact actions before a team task runs. The prompts of plan and
/// synthesis tasks are written by JeoBts around other texts: the plan is scanned for the
/// owner's request only, and the synthesis for nothing, because everything in it was scanned
/// as a request or an item before.
fn risk_text(run: &DelegationRun, task: &TaskRecord, kind: DelegationTaskKind) -> String {
    let item = run.items.iter().find(|i| i.task_id == Some(task.id));
    match (kind, item) {
        (DelegationTaskKind::Plan, _) => run.request.clone(),
        (DelegationTaskKind::Item, Some(item)) => item_risk(run, item),
        (DelegationTaskKind::Item, None) => task.prompt.clone(),
        (DelegationTaskKind::Synthesis, _) => String::new(),
    }
}

/// The part of an item's brief that asks for something: the job, and the results of other
/// bots it builds on. What was said in the chat before is background; a dangerous command in
/// it was dealt with when it was given.
fn item_risk(run: &DelegationRun, item: &DelegationItem) -> String {
    team_text::brief(run, item, "")
}

/// How an attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Judgement {
    pub(crate) outcome: AttemptOutcome,
    pub(crate) code: Option<String>,
    /// Seconds the attempt's login gets no new items.
    pub(crate) cool_secs: Option<i64>,
}

/// The task ended only because JeoBts did, by a crash or a regular stop.
pub(crate) fn ended_with_jeobts(task: &TaskRecord) -> bool {
    match task.state {
        TaskState::Failed => task.stage == "recovered",
        TaskState::Cancelled => task.error_text.as_deref() == Some(STOPPED_WITH_JEOBTS),
        _ => false,
    }
}

/// The owner answered the confirmation of a live task with "dry run instead".
pub(crate) fn chose_dry_run(task: &TaskRecord) -> bool {
    task.confirm_choice_label.as_deref() == Some(CONFIRM_OPT_DRY_RUN)
}

/// Judge a finished task by the table in design 3.6. `failure` is the code of its `failure`
/// event.
pub(crate) fn judge(task: &TaskRecord, objective: &str, failure: Option<&str>) -> Judgement {
    let end = |outcome, code: Option<&str>, cool_secs| Judgement {
        outcome,
        code: code.map(str::to_string),
        cool_secs,
    };
    let dry = task.dry_run || task.execution_options.dry_run;
    // The owner did not want it done, whatever the test run said.
    if chose_dry_run(task) && !dry && task.state.is_terminal() {
        return end(AttemptOutcome::Owner, Some(code::DRY_RUN_CONFIRMED), None);
    }
    // From here on files may have changed, so nothing is repeated without the owner.
    let coding = task.execution_options.role == Some(AgentRole::Coding) && !dry;
    match task.state {
        TaskState::Done => {
            let answer = task.result_text.as_deref().unwrap_or("");
            match answer_problem(&task.prompt, objective, answer) {
                None => end(AttemptOutcome::Ok, None, None),
                Some(problem) if coding => end(AttemptOutcome::Uncertain, Some(problem), None),
                Some(problem) => end(AttemptOutcome::BadResult, Some(problem), None),
            }
        }
        _ if ended_with_jeobts(task) => {
            let outcome = if coding {
                AttemptOutcome::Uncertain
            } else {
                AttemptOutcome::Unavailable
            };
            end(outcome, Some(code::RECOVERED), None)
        }
        TaskState::Failed => {
            let code = failure.unwrap_or("error");
            match code {
                // These end a task before anything was started.
                code::NOT_ALLOWED
                | code::NOT_ON_TEAM
                | code::NO_FOLDER
                | code::NOT_STARTED
                | "bot_paused"
                | "bot_missing" => end(AttemptOutcome::Unavailable, Some(code), None),
                // Found out before the agent starts, so no file was touched.
                "not_authenticated" | "not_installed" => end(
                    AttemptOutcome::Unavailable,
                    Some(code),
                    Some(COOL_LOGIN_SECS),
                ),
                _ if coding => end(AttemptOutcome::Uncertain, Some(code), None),
                "timeout" | "bad_response" => end(AttemptOutcome::BadResult, Some(code), None),
                "transport_error" | "cli_retryable" => end(
                    AttemptOutcome::Unavailable,
                    Some(code),
                    Some(COOL_SERVICE_SECS),
                ),
                "http_401" | "http_402" | "http_403" | "missing_api_key" | "no_provider"
                | CLI_LOGIN | CLI_LIMIT => end(
                    AttemptOutcome::Unavailable,
                    Some(code),
                    Some(COOL_LOGIN_SECS),
                ),
                c if team_text::is_service_trouble(c) => end(
                    AttemptOutcome::Unavailable,
                    Some(c),
                    Some(COOL_SERVICE_SECS),
                ),
                _ => end(AttemptOutcome::Unavailable, Some(code), None),
            }
        }
        // Cancelled, by the owner or by the run's clock.
        _ => {
            let error = task.error_text.as_deref().unwrap_or("");
            let code = if reason::NO_TIME.is(error) {
                code::NO_TIME
            } else if coding && task.started_at.is_some() {
                code::CANCELLED_AT_WORK
            } else {
                code::CANCELLED
            };
            end(AttemptOutcome::Owner, Some(code), None)
        }
    }
}

/// Everything needed to start an item.
#[derive(Debug)]
pub(crate) struct ItemStart {
    pub(crate) bot: BotConfig,
    pub(crate) route: RouteReason,
    pub(crate) lane: String,
    pub(crate) prompt: String,
    pub(crate) coding: bool,
    pub(crate) mode: Option<ExecutionMode>,
    /// See `TeamTaskOrder::confirm`.
    pub(crate) confirm: Option<ConfirmSpec>,
    pub(crate) after_channel_text: bool,
}

#[derive(Debug)]
pub(crate) enum StartCheck {
    Go(Box<ItemStart>),
    /// No bot can take the item now. `coding`: it would have to change files.
    Nobody {
        coding: bool,
        route: Box<RouteReason>,
    },
    /// A bot was found, but there is no room yet.
    Wait,
}

/// A task to create for a run.
pub(crate) struct TeamTaskOrder<'a> {
    pub(crate) link: DelegatedTaskLink<'a>,
    pub(crate) bot: &'a BotConfig,
    pub(crate) title: String,
    pub(crate) prompt: String,
    pub(crate) coding: bool,
    pub(crate) mode: Option<ExecutionMode>,
    /// The card without the prompt, which is added when the task is created.
    pub(crate) confirm: Option<ConfirmSpec>,
    /// The chat before the run, as far as this task gets it or something made from it, holds
    /// text of people in a channel.
    pub(crate) after_channel_text: bool,
    /// Key of the canned reply for dry runs.
    pub(crate) mock_key: &'a str,
    /// Why this bot gets the item; stored together with the task.
    pub(crate) route: Option<&'a RouteReason>,
}

/// Why a team task was not created.
#[derive(Debug)]
pub(crate) enum OrderError {
    /// Trying again later may work: no room, or the run has moved on.
    Later(BotsError),
    /// It will never work like this, for example because of a bot's settings.
    Never(String),
}

impl From<BotsError> for OrderError {
    fn from(e: BotsError) -> Self {
        match e {
            BotsError::InvalidArg(msg) => Self::Never(msg),
            BotsError::Store(StoreError::InvalidArg(msg)) => Self::Never(msg),
            e => Self::Later(e),
        }
    }
}

impl From<StoreError> for OrderError {
    fn from(e: StoreError) -> Self {
        BotsError::from(e).into()
    }
}

impl BotOrchestrator {
    /// Check a claimed team task once more, right before it runs. The owner may have
    /// confirmed it a day after it was created, and may have changed the team, the bot or
    /// its rights in the meantime.
    pub(crate) fn check_team_task(
        &self,
        db: &StateDb,
        task: &TaskRecord,
        link: &DelegationProvenance,
    ) -> Result<TeamTaskStart, TeamTaskStop> {
        let stop = |code, message: &str| TeamTaskStop {
            code,
            message: message.to_string(),
        };
        let gone = || stop(code::NOT_ON_TEAM, "the team run has ended");
        let run = db.get_delegation(&link.run_id).ok().flatten();
        let run = run.filter(|r| !r.state.is_terminal()).ok_or_else(gone)?;
        let today = self
            .team_config()
            .map_err(|e| stop(code::NOT_ON_TEAM, &e.to_string()))?;
        if link.kind == DelegationTaskKind::Item {
            let coding = task.execution_options.role == Some(AgentRole::Coding);
            let slug = task.bot_slug.as_str();
            let cfg = stricter_config(&run.config, &today);
            let bot = self.find_bot(slug).ok().flatten().filter(|b| !b.paused);
            let worker = cfg.worker(slug).filter(|w| w.enabled);
            let on_team =
                cfg.enabled && bot.is_some() && (worker.is_some() || slug == run.host_slug);
            if coding {
                let writes = bot.is_some_and(|b| b.access_mode != AccessMode::Readonly);
                if !(on_team && writes && worker.is_some_and(|w| w.allow_coding)) {
                    return Err(stop(
                        code::NOT_ALLOWED,
                        "this bot is no longer allowed to change files for the team",
                    ));
                }
                let folder = task.execution_options.workspace_override.as_deref();
                let folder = folder.unwrap_or_default();
                let forbidden = self.home.forbidden_roots();
                let forbidden: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
                if validate_coding_workspace_path(Path::new(folder), &forbidden).is_err() {
                    let why = reason::NO_FOLDER.text(&run);
                    let folder = redact_workspace_display(folder);
                    return Err(stop(code::NO_FOLDER, &format!("{why}{folder}")));
                }
            } else if !on_team {
                return Err(stop(
                    code::NOT_ON_TEAM,
                    "this bot no longer works for the team",
                ));
            }
        }
        Ok(TeamTaskStart {
            save_to_memory: link.kind == DelegationTaskKind::Item && today.save_to_memory,
            risk_text: risk_text(&run, task, link.kind),
        })
    }

    /// Route an item and see whether it can start now. Reads only.
    pub(crate) fn check_item_start(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        item: &DelegationItem,
        visit: &Visit<'_>,
    ) -> Result<StartCheck, BotsError> {
        let run = &facts.run;
        let RoutePick {
            target,
            coding,
            reason: mut route,
        } = self.route_team_item(run, item)?;
        let slug = match target {
            RouteTarget::Worker(slug) => slug,
            RouteTarget::Host => run.host_slug.clone(),
            RouteTarget::Nobody => {
                let route = Box::new(route);
                return Ok(StartCheck::Nobody { coding, route });
            }
        };
        // The host is not on the roster. It gets no limit of its own and never codes.
        let host = TeamWorker {
            slug: run.host_slug.clone(),
            max_parallel: facts.cfg.max_parallel,
            ..TeamWorker::default()
        };
        let worker = facts.cfg.worker(&slug).unwrap_or(&host);
        let Some(bot) = self.find_bot(&slug)? else {
            return Ok(StartCheck::Wait);
        };
        // A dry run never starts a coding agent, not even its planning step.
        let gate = decide_delegation(worker, coding && !run.dry_run, facts.cfg.approval);
        let coding = gate.is_coding();
        let context = self.team_context(db, run);
        let prompt = team_text::brief(run, item, &context.text);
        let choice = coding.then(|| {
            let choice = CodingChoice::of(worker, &bot);
            self.named_coding_choice(choice, &bot)
        });
        // Without the name on the card another login would be blamed for what happens.
        let named = choice.as_ref().map(|choice| TeamWorker {
            mode: Some(choice.mode().to_string()),
            ..worker.clone()
        });
        let lane = self.worker_lane(named.as_ref().unwrap_or(worker), &bot, coding);
        let mode = match &choice {
            Some(choice) => Some(choice.mode()),
            None => worker
                .mode
                .as_deref()
                .and_then(|m| parse_execution_mode(m).ok()),
        };
        let confirm = if gate.needs_confirm() {
            Some(item_question(run, item, &bot, choice.as_ref()))
        } else {
            let risk = item_risk(run, item);
            detect_confirmation_requirement(&bot, &risk, false, run.dry_run).map(|spec| {
                ConfirmSpec {
                    card: ConfirmCard {
                        title: clamp_task_title(&item.title),
                        ..spec.card.clone()
                    },
                    ..spec.without_dry_run()
                }
            })
        };
        // A parked task uses no slot, so it needs no room.
        if confirm.is_none() && !facts.has_room(worker, route.pool.as_deref(), visit) {
            return Ok(StartCheck::Wait);
        }
        keep_flags(&mut route, item);
        Ok(StartCheck::Go(Box::new(ItemStart {
            lane,
            bot,
            route,
            prompt,
            coding,
            mode,
            confirm,
            after_channel_text: context.channel_text || facts.has_channel_text(),
        })))
    }

    /// The last turns of the chat a run belongs to.
    pub(crate) fn team_context(&self, db: &StateDb, run: &DelegationRun) -> ChatContext {
        if let Some(session) = run.session_id.as_deref() {
            return recent_context(db, session, &run.created_at);
        }
        let chat = db.delegation_chat(&run.id).unwrap_or_default();
        ChatContext {
            text: chat.context,
            channel_text: chat.channel_text,
        }
    }

    /// Create a task of a run and tell the executor. It never joins the task chain of the
    /// chat session; the run itself is the link.
    pub(crate) fn order_team_task(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        order: TeamTaskOrder<'_>,
        visit: &mut Visit<'_>,
    ) -> Result<(), OrderError> {
        let run = &facts.run;
        let bot = order.bot;
        let workspace = order.coding.then(|| coding_workspace(bot));
        let mut mocks = db.delegation_mock_replies(&run.id)?;
        let mock = mocks.remove(order.mock_key);
        let mut ask = AskOptions {
            dry_run: run.dry_run,
            role: Some(if order.coding {
                AgentRole::Coding
            } else {
                AgentRole::Chat
            }),
            ask_timeout_secs: Some(u64::from(facts.cfg.item_timeout_secs)),
            workspace_override: workspace,
            origin: match run.origin {
                DelegationOrigin::Web => RequestOrigin::OwnerWebUi,
                DelegationOrigin::Cli | DelegationOrigin::Tui => RequestOrigin::LocalOwner,
            },
            mock_replies: mock
                .map(|text| BTreeMap::from([(bot.slug.clone(), text)]))
                .unwrap_or_default(),
            after_channel_text: order.after_channel_text,
            ..AskOptions::default()
        };
        let confirm = order.confirm.map(|c| c.with_prompt(&order.prompt, &ask));
        if let Some(confirm) = &confirm {
            ask.card = Some(confirm.card.clone());
            ask.confirmed_bot = Some(Box::new(bot.clone()));
        }
        let mode = resolve_task_target_and_mode(self, bot, &mut ask, order.mode.as_ref())?;
        let (thinking, _) = self.resolve_thinking_level(None, bot)?;
        let input = NewTaskInput {
            bot_slug: bot.slug.clone(),
            title: task_title(&order.title, &ask),
            prompt: order.prompt,
            mode,
            requested_thinking: thinking,
            parent_task_id: None,
            execution_options: ask_options_to_persisted(&ask),
        };
        let confirm = confirm.as_ref();
        let confirm = confirm.map(|c| (c.question.as_str(), c.options.as_slice()));
        let task = match (&order.link, order.route) {
            (DelegatedTaskLink::Item { item_id, lane }, Some(route)) => {
                db.start_item_task(&run.id, (*item_id, lane), route, input, confirm)?
            }
            _ => db.create_delegated_task(&run.id, order.link, input, confirm, None)?,
        };
        let event = if task.state == TaskState::NeedsConfirm {
            TaskActivityEvent::NeedsConfirm(task)
        } else {
            TaskActivityEvent::Submitted(task)
        };
        (visit.announce)(event);
        Ok(())
    }

    /// Risk question for a plan task; the owner's request is all that counts.
    pub(crate) fn plan_confirmation(
        &self,
        host: &BotConfig,
        run: &DelegationRun,
    ) -> Option<ConfirmSpec> {
        detect_confirmation_requirement(host, &run.request, false, run.dry_run)
    }
}

/// What earlier decisions found out stays with the item: a new route does not know that the
/// planner had named a stranger.
fn keep_flags(route: &mut RouteReason, item: &DelegationItem) {
    use jeo_bot_agent::worker_router::FLAG_UNKNOWN_SUGGESTION as STRANGER;
    let had = |r: &RouteReason| r.flags.iter().any(|f| f == STRANGER);
    if item.route.as_ref().is_some_and(had) && !had(route) {
        route.flags.push(STRANGER.to_string());
    }
}

/// Always set on coding items, so that two of them never work in one folder at a time.
fn coding_workspace(bot: &BotConfig) -> PathBuf {
    let path = Path::new(bot.coding_workspace.as_deref().unwrap_or(&bot.workspace));
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The card for the owner. The brief that is added to it may hold text from the web or from
/// another bot, so the card says whose text that is.
fn item_question(
    run: &DelegationRun,
    item: &DelegationItem,
    bot: &BotConfig,
    coding: Option<&CodingChoice>,
) -> ConfirmSpec {
    let mut card = ConfirmCard {
        title: clamp_task_title(&item.title),
        ..ConfirmCard::default()
    };
    let mut question = match coding {
        Some(CodingChoice { agent, model, .. }) => {
            let workspace = coding_workspace(bot).to_string_lossy().into_owned();
            let words = agent_words(*agent, model.as_deref());
            card.kind = ConfirmKind::Coding;
            card.agent = agent.map(|a| a.as_str().to_string());
            card.model = model.clone();
            card.folder = Some(redact_workspace_display(&workspace));
            coding_question(&bot.slug, &words, &workspace, &item.title)
        }
        None => format!("Confirm execution for @{}: {}", bot.slug, item.title),
    };
    let mut quoted: Vec<String> = Vec::new();
    for source in team_text::sources(run, item) {
        let from = format!(
            "@{}",
            source.worker_slug.as_deref().unwrap_or(&run.host_slug)
        );
        if !quoted.contains(&from) {
            quoted.push(from);
        }
    }
    if !quoted.is_empty() {
        question += &format!("\nContains text from {}.", quoted.join(", "));
        card.from_bots = quoted;
    }
    let spec = ConfirmSpec {
        question,
        options: vec![
            CONFIRM_OPT_PROCEED.to_string(),
            CONFIRM_OPT_DRY_RUN.to_string(),
            CONFIRM_OPT_CANCEL.to_string(),
        ],
        card,
    };
    if spec.card.kind == ConfirmKind::Coding {
        spec
    } else {
        spec.without_dry_run()
    }
}

/// When a login may be used again, or `None` when it needs no rest. The smart router (`auto`)
/// already goes elsewhere by itself.
pub(crate) fn cool_until(judged: &Judgement, lane: &str, now: i64) -> Option<i64> {
    judged
        .cool_secs
        .filter(|_| lane != AUTO_LANE)
        .map(|secs| now + secs)
}

fn last_event_payload(db: &StateDb, task_id: u64, kind: &str) -> Option<Value> {
    let events = db.list_task_events(task_id, 0, TASK_EVENTS).ok()?;
    let last = events.into_iter().rev().find(|e| e.event_kind == kind)?;
    last.payload_json
}

/// The code of a task's `failure` event.
pub(crate) fn failure_code_of(db: &StateDb, task_id: u64) -> Option<String> {
    let payload = last_event_payload(db, task_id, TASK_FAILURE_EVENT)?;
    payload.get("code")?.as_str().map(str::to_string)
}

/// What JEV's evaluation of a finished task is worth: a label, and only when the model that
/// gave it is calibrated.
pub(crate) fn acceptance_of(db: &StateDb, task_id: u64) -> Acceptance {
    let Some(verdict) = last_event_payload(db, task_id, "eval_run") else {
        return Acceptance::Unverified;
    };
    let text = |key: &str| verdict.get(key).and_then(Value::as_str).unwrap_or("");
    let fallback = verdict.get("fallback_used") != Some(&Value::Bool(false));
    match text("status") {
        _ if fallback || !is_calibrated_tier(text("tier")) => Acceptance::Unverified,
        "pass" => Acceptance::Holds,
        "" => Acceptance::Unverified,
        _ => Acceptance::DoesNotHold,
    }
}

#[cfg(test)]
mod tests;
