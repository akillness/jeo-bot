//! The state machine of a team run (design section 5).
//!
//! `next_step` looks at what is stored and names the next step without changing anything.
//! `advance_team_run` takes the run's lease and carries steps out until there is none left.
//! Every step is a compare-and-swap in the database and everything it needs is stored, so a
//! run goes on after a crash at any point, and two processes never do a step twice.

use crate::team_items::{
    acceptance_of, chose_dry_run, cool_until, ended_with_jeobts, failure_code_of, judge, ItemStart,
    Judgement, OrderError, StartCheck, TeamTaskOrder,
};
use crate::team_router::team_mentions;
use crate::team_text::reason::{self, Reason};
use crate::team_text::{self, code, PlanReply, Teammate};
use crate::team_trouble::is_passing;
use crate::{BotOrchestrator, BotsError};
use chrono::{DateTime, Utc};
use jeo_bot_agent::worker_router::{
    may_retry, stricter_config, RouteTarget, FLAG_UNKNOWN_SUGGESTION,
};
use jeo_bot_store::{DelegatedTaskLink, LiveTeamTask, NewDelegationItem, StateDb};
use jeo_bot_types::{
    AgentRole, AttemptOutcome, DelegationAttempt, DelegationItem, DelegationRun, DelegationState,
    DelegationTaskKind, OwnerQuestion, RequestShape, TaskActivityEvent, TaskRecord, TaskState,
    TeamApproval, TeamConfigFile, TeamPlanner, TeamWorker, WorkerState, MAX_LIVE_TEAM_TASKS,
};
use std::collections::BTreeSet;

/// Longer than one visit can take; a dead process gives its lease back earlier.
const RUN_LEASE_MS: i64 = 30_000;
/// Far more steps than one visit needs. It ends the visit if a step should ever change
/// nothing.
const MAX_STEPS_PER_VISIT: usize = 64;
/// A plan or a summary is asked for at most twice, however often JeoBts restarts.
const MAX_HOST_TASKS: usize = 2;
/// A run where nothing is queued or running closes after this time.
const IDLE_CLOSE_SECS: i64 = 24 * 60 * 60;

/// What one `advance_team_run` call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdvanceOutcome {
    /// Nothing to do until a task finishes or the owner acts.
    Idle,
    /// The run moved.
    Advanced,
    /// The run is in a terminal state.
    Finished,
}

/// What the calling executor brings along.
pub(crate) struct Visit<'a> {
    /// The executor runs everything as a dry run, so it leaves live runs alone.
    pub(crate) dry_run: bool,
    /// Executor threads without work. A function, because threads take work during a visit.
    pub(crate) free_slots: &'a dyn Fn() -> usize,
    pub(crate) now: DateTime<Utc>,
    pub(crate) announce: &'a mut dyn FnMut(TaskActivityEvent),
}

/// Everything stored about a run at one moment.
pub(crate) struct RunFacts {
    pub(crate) run: DelegationRun,
    /// The settings of the run or of today, whichever are stricter.
    pub(crate) cfg: TeamConfigFile,
    tasks: Vec<TaskRecord>,
    attempts: Vec<DelegationAttempt>,
    /// Items whose outcome is not final.
    open: BTreeSet<i64>,
    /// Queued and running team tasks of all runs.
    live: Vec<LiveTeamTask>,
    work_secs: u64,
}

impl RunFacts {
    fn task(&self, id: Option<u64>) -> Option<&TaskRecord> {
        self.tasks.iter().find(|t| Some(t.id) == id)
    }

    fn tasks_of(&self, kind: DelegationTaskKind) -> Vec<&TaskRecord> {
        let is_kind = |t: &&TaskRecord| {
            let link = t.execution_options.delegation.as_ref();
            link.is_some_and(|l| l.kind == kind)
        };
        self.tasks.iter().filter(is_kind).collect()
    }

    /// A task of the run got text of people in a channel, so what was made of it may repeat it.
    pub(crate) fn has_channel_text(&self) -> bool {
        let mut tasks = self.tasks.iter();
        tasks.any(|t| t.execution_options.has_channel_text())
    }

    fn last_attempt(&self, item: &DelegationItem) -> Option<&DelegationAttempt> {
        let mut own = self.attempts.iter().rev();
        own.find(|a| a.item_id == item.id && a.attempt == item.attempt)
    }

    fn open_items(&self) -> impl Iterator<Item = &DelegationItem> {
        let items = self.run.items.iter();
        items.filter(|i| self.open.contains(&i.id))
    }

    fn is_done(&self, ordinal: u32) -> bool {
        let mut items = self.run.items.iter();
        items.any(|i| i.ordinal == ordinal && i.state == "done" && !self.open.contains(&i.id))
    }

    /// No task of the run is queued or running.
    fn is_quiet(&self) -> bool {
        let working = |t: &TaskRecord| matches!(t.state, TaskState::Queued | TaskState::Running);
        !self.tasks.iter().any(working)
    }

    fn waited_too_long(&self, now: DateTime<Utc>) -> bool {
        let since = DateTime::parse_from_rfc3339(&self.run.updated_at);
        self.is_quiet() && since.is_ok_and(|t| (now - t.to_utc()).num_seconds() >= IDLE_CLOSE_SECS)
    }

    /// The run has used up the time its tasks may work.
    fn is_out_of_time(&self) -> bool {
        self.work_secs >= work_limit_secs(&self.run, &self.cfg)
    }

    /// Room for one more task that needs a slot, whoever does it.
    fn has_slot(&self, visit: &Visit<'_>) -> bool {
        let waiting = self.live.iter().filter(|t| t.queued).count();
        self.live.len() < MAX_LIVE_TEAM_TASKS as usize && (visit.free_slots)() > waiting
    }

    /// Room for an item of this worker: a slot, and nobody above their limit.
    pub(crate) fn has_room(
        &self,
        worker: &TeamWorker,
        pool: Option<&str>,
        visit: &Visit<'_>,
    ) -> bool {
        let count = |keep: &dyn Fn(&LiveTeamTask) -> bool| {
            self.live.iter().filter(|t| t.is_item && keep(t)).count()
        };
        let pool = pool.and_then(|name| self.cfg.pools.iter().find(|p| p.name == name));
        self.has_slot(visit)
            && count(&|t| t.run_id == self.run.id) < usize::from(self.cfg.max_parallel)
            && count(&|t| t.bot_slug == worker.slug) < usize::from(worker.max_parallel)
            && pool.is_none_or(|p| {
                count(&|t| t.pool.as_ref() == Some(&p.name)) < usize::from(p.max_parallel)
            })
    }
}

/// `item_timeout * (2 * waves + 3)`. A wave is what can only happen after something else:
/// more items than run at a time, a chain of dependencies, or one bot with several items.
fn work_limit_secs(run: &DelegationRun, cfg: &TeamConfigFile) -> u64 {
    let items = run.items.len();
    let mut chain: Vec<(u32, usize)> = Vec::with_capacity(items);
    for item in &run.items {
        let before = chain.iter().filter(|(o, _)| item.depends_on.contains(o));
        let length = before.map(|(_, len)| *len).max().unwrap_or(0) + 1;
        chain.push((item.ordinal, length));
    }
    let per_bot = cfg.workers.iter().map(|w| {
        let own = run.items.iter();
        let own = own.filter(|i| i.worker_slug.as_ref() == Some(&w.slug));
        own.count().div_ceil(usize::from(w.max_parallel.max(1)))
    });
    let waves = per_bot
        .chain(chain.iter().map(|(_, len)| *len))
        .chain([items.div_ceil(usize::from(cfg.max_parallel.max(1)))])
        .max()
        .unwrap_or(0);
    u64::from(cfg.item_timeout_secs) * (2 * waves as u64 + 3)
}

/// One change of a run.
enum Step {
    /// The host writes the plan. `problem`: why its first one could not be used.
    AskPlan {
        problem: Option<String>,
    },
    /// The host writes the final answer.
    AskSummary,
    /// Store the plan and route it.
    Plan {
        items: Vec<NewDelegationItem>,
        strangers: BTreeSet<u32>,
    },
    /// Route a stored plan and let it start; a crash came in between.
    Open,
    StartItem(i64, Box<ItemStart>),
    /// Whether an item can start could not be found out.
    Stuck(i64, BotsError),
    CloseAttempt(i64, u32, Judgement, Option<i64>),
    Freeze {
        item: i64,
        state: &'static str,
        result: Option<String>,
        error: Option<String>,
        /// The finished task, for the label of its evaluation.
        judge: Option<u64>,
    },
    AskOwner(i64, OwnerQuestion),
    /// Back to waiting, for another bot.
    Reopen(i64, u32),
    /// Take items out of a run that has no time left or that nobody looks after.
    CutOff(Vec<Cut>),
    ToSummary,
    End {
        state: DelegationState,
        result: Option<String>,
        error: Option<String>,
    },
}

/// How an item leaves a run before its work is done.
struct Cut {
    item: i64,
    /// A queued, parked or running task to cancel.
    task: Option<u64>,
    attempt: Option<u32>,
    state: &'static str,
    why: Reason,
}

impl Step {
    /// The item this step is for, if trouble with it leaves the other items alone.
    fn starts(&self) -> Option<i64> {
        match self {
            Self::StartItem(item, _) | Self::Stuck(item, _) => Some(*item),
            _ => None,
        }
    }

    fn freeze(item: &DelegationItem, state: &'static str, error: impl Into<String>) -> Self {
        Self::Freeze {
            item: item.id,
            state,
            result: None,
            error: Some(error.into()),
            judge: None,
        }
    }

    fn end(state: DelegationState, error: impl Into<String>) -> Self {
        Self::End {
            state,
            result: None,
            error: Some(error.into()),
        }
    }

    fn answer(text: String) -> Self {
        Self::End {
            state: DelegationState::Done,
            result: Some(text),
            error: None,
        }
    }
}

struct RunLease<'a> {
    db: &'a StateDb,
    key: String,
}

impl Drop for RunLease<'_> {
    fn drop(&mut self) {
        let _ = self.db.release_lease(&self.key);
    }
}

impl BotOrchestrator {
    /// Move a run as far as it goes right now. Called by the coordinator thread. Without a
    /// step to do it only reads.
    pub(crate) fn advance_team_run(
        &self,
        id: &str,
        visit: &mut Visit<'_>,
    ) -> Result<AdvanceOutcome, BotsError> {
        let db = self.home.open_db()?;
        let moved = self.move_run(&db, id, visit);
        moved.or_else(|e| self.visit_failed(id, &e, visit.now.timestamp()))
    }

    fn move_run(
        &self,
        db: &StateDb,
        id: &str,
        visit: &mut Visit<'_>,
    ) -> Result<AdvanceOutcome, BotsError> {
        let Some(facts) = self.run_facts(db, id)? else {
            return Ok(AdvanceOutcome::Finished);
        };
        if visit.dry_run && !facts.run.dry_run {
            return Ok(AdvanceOutcome::Idle);
        }
        // Items that could not be started in this visit. The others go on without them.
        let mut stuck = BTreeSet::new();
        if self.next_step(db, &facts, &stuck, visit)?.is_none() {
            take_notes_back(db, &facts, &stuck)?;
            return Ok(AdvanceOutcome::Idle);
        }
        let key = format!("orch-run:{id}");
        if !db.try_acquire_lease(&key, RUN_LEASE_MS)? {
            return Ok(AdvanceOutcome::Idle);
        }
        let _lease = RunLease { db, key };
        let mut outcome = AdvanceOutcome::Idle;
        for _ in 0..MAX_STEPS_PER_VISIT {
            // Look again: before the lease was ours another process may have moved the run.
            let Some(facts) = self.run_facts(db, id)? else {
                return Ok(AdvanceOutcome::Finished);
            };
            let Some(step) = self.next_step(db, &facts, &stuck, visit)? else {
                take_notes_back(db, &facts, &stuck)?;
                break;
            };
            let item = step.starts();
            match (self.carry_out(db, &facts, step, visit), item) {
                (Ok(()), _) => outcome = AdvanceOutcome::Advanced,
                // The next look decides.
                (Err(e), _) if is_passing(&e) => break,
                (Err(e), Some(item)) => {
                    let who = (&facts.run, Some(item));
                    match self.step_failed(db, who, &e, false, visit.now.timestamp()) {
                        Some(why) => {
                            let error = format!("{}{why}", reason::NOT_STARTED.text(&facts.run));
                            db.snapshot_item_result(item, "failed", None, Some(&error))?;
                            outcome = AdvanceOutcome::Advanced;
                        }
                        None => {
                            stuck.insert(item);
                        }
                    }
                }
                (Err(e), None) => return Err(e),
            }
        }
        Ok(outcome)
    }

    /// The host cannot do this task any more, so the run goes on without it.
    fn host_cannot(&self, db: &StateDb, run: &DelegationRun, e: &OrderError, now: i64) -> bool {
        match e {
            OrderError::Never(_) => true,
            OrderError::Later(e) => {
                self.is_last_try(&run.id, e, now)
                    && self.step_failed(db, (run, None), e, false, now).is_some()
            }
        }
    }

    /// `None` when the run has ended or is gone.
    fn run_facts(&self, db: &StateDb, id: &str) -> Result<Option<RunFacts>, BotsError> {
        let Some(run) = db.get_delegation(id)?.filter(|r| !r.state.is_terminal()) else {
            return Ok(None);
        };
        Ok(Some(RunFacts {
            cfg: stricter_config(&run.config, &self.team_config()?),
            tasks: db.list_delegation_tasks(id)?,
            attempts: db.list_delegation_attempts(id)?,
            open: db.unfrozen_item_ids(id)?,
            live: db.list_live_team_tasks()?,
            work_secs: db.run_work_secs(id)?,
            run,
        }))
    }

    /// The next step of a run, or `None` while it waits. Changes nothing.
    fn next_step(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        stuck: &BTreeSet<i64>,
        visit: &Visit<'_>,
    ) -> Result<Option<Step>, BotsError> {
        let run = &facts.run;
        if !facts.cfg.enabled {
            let why = reason::TURNED_OFF.text(run);
            return Ok(Some(Step::end(DelegationState::Cancelled, why)));
        }
        match run.state {
            DelegationState::Planning => self.next_planning_step(db, facts, visit),
            DelegationState::AwaitingApproval => Ok(facts
                .waited_too_long(visit.now)
                .then(|| Step::end(DelegationState::Failed, reason::NOT_CONFIRMED.text(run)))),
            DelegationState::Running => self.next_running_step(db, facts, stuck, visit),
            DelegationState::Synthesizing => Ok(next_summary_step(facts, visit)),
            _ => Ok(None),
        }
    }

    fn next_planning_step(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        visit: &Visit<'_>,
    ) -> Result<Option<Step>, BotsError> {
        let run = &facts.run;
        let plan = |items| Step::Plan {
            items,
            strangers: BTreeSet::new(),
        };
        let whole = || Ok::<_, BotsError>(plan(self.whole_plan(facts)?));
        if !run.items.is_empty() {
            return Ok(Some(Step::Open));
        }
        let tasks = facts.tasks_of(DelegationTaskKind::Plan);
        let last = tasks.last().copied();
        let waiting = last.is_none_or(|t| t.state == TaskState::NeedsConfirm);
        if waiting && facts.waited_too_long(visit.now) {
            return Ok(Some(Step::end(
                DelegationState::Failed,
                reason::NOT_CONFIRMED.text(run),
            )));
        }
        if run
            .gate
            .as_ref()
            .is_some_and(|g| g.shape == RequestShape::Single)
        {
            return Ok(Some(whole()?));
        }
        // The text of a dry run is no plan, unless a canned one was given.
        let no_model = || {
            Ok::<_, BotsError>(
                run.dry_run && !db.delegation_mock_replies(&run.id)?.contains_key("plan"),
            )
        };
        if run.config.planner == TeamPlanner::Rules || no_model()? {
            let named = self.named_bots(run)?;
            let items = team_text::plan_by_rules(&run.request, &named, facts.cfg.max_items);
            return Ok(Some(plan(items)));
        }
        let ask_again = |problem| {
            if tasks.len() >= MAX_HOST_TASKS {
                return whole().map(Some);
            }
            Ok(facts.has_slot(visit).then_some(Step::AskPlan { problem }))
        };
        let Some(task) = last else {
            return Ok(facts
                .has_slot(visit)
                .then_some(Step::AskPlan { problem: None }));
        };
        Ok(match task.state {
            TaskState::Queued | TaskState::Running | TaskState::NeedsConfirm => None,
            // A restart says nothing about the bot, so the plan is asked for once more.
            _ if ended_with_jeobts(task) => ask_again(None)?,
            TaskState::Cancelled => Some(Step::end(
                DelegationState::Cancelled,
                reason::PLAN_CANCELLED.text(run),
            )),
            TaskState::Failed => Some(whole()?),
            TaskState::Done if chose_dry_run(task) => Some(Step::end(
                DelegationState::Cancelled,
                reason::PLAN_WAS_DRY.text(run),
            )),
            TaskState::Done => {
                let reply = task.result_text.as_deref().unwrap_or("");
                let named = self.named_bots(run)?;
                let in_request = team_mentions(&run.config, &run.request).len();
                let reply = team_text::parse_plan(reply, &facts.cfg);
                match reply.and_then(|r| r.for_named(&named, in_request == 1)) {
                    Ok(PlanReply::Answer(text)) if in_request > 0 => {
                        let left = team_text::leftovers_of_direct(run, &self.bots_now(run)?);
                        Some(Step::answer(team_text::with_footer(&text, &left.footer())))
                    }
                    Ok(PlanReply::Answer(text)) => Some(Step::answer(text)),
                    Ok(PlanReply::Question(text)) => Some(Step::answer(text)),
                    Ok(PlanReply::Items { items, strangers }) => {
                        Some(Step::Plan { items, strangers })
                    }
                    Err(problem) => ask_again(Some(problem))?,
                }
            }
        })
    }

    fn next_running_step(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        stuck: &BTreeSet<i64>,
        visit: &Visit<'_>,
    ) -> Result<Option<Step>, BotsError> {
        // Finished work first: what is stored about it decides everything after it.
        for item in facts.open_items() {
            if let Some(step) = harvest(db, facts, item) {
                return Ok(Some(step));
            }
        }
        if facts.waited_too_long(visit.now) {
            // All at once: closing one item counts as activity.
            let cuts: Vec<Cut> = facts.open_items().map(give_up_waiting).collect();
            if !cuts.is_empty() {
                return Ok(Some(Step::CutOff(cuts)));
            }
        }
        if facts.is_out_of_time() {
            let items = facts.open_items();
            let cuts: Vec<Cut> = items.filter_map(|i| cut_for_time(facts, i)).collect();
            if !cuts.is_empty() {
                return Ok(Some(Step::CutOff(cuts)));
            }
        }
        for item in facts.open_items() {
            let ready = item.task_id.is_none()
                && !stuck.contains(&item.id)
                && item.ask_owner.is_none()
                && item.depends_on.iter().all(|d| facts.is_done(*d));
            if !ready {
                continue;
            }
            let check = match self.check_item_start(db, facts, item, visit) {
                Ok(check) => check,
                Err(e) => return Ok(Some(Step::Stuck(item.id, e))),
            };
            match check {
                StartCheck::Go(start) => return Ok(Some(Step::StartItem(item.id, start))),
                // Only live work may ask the owner; a dry run must not wait for anybody.
                StartCheck::Nobody { coding, .. }
                    if coding && !facts.run.dry_run && self.lacks_ai().is_none() =>
                {
                    return Ok(Some(Step::AskOwner(item.id, OwnerQuestion::NoWorker)))
                }
                StartCheck::Nobody { route, .. } => {
                    // After an attempt its own error says more than "nobody".
                    let last = facts.last_attempt(item).and_then(|a| facts.task(a.task_id));
                    let error = last.and_then(|t| t.error_text.clone());
                    let error = error.unwrap_or_else(|| match self.lacks_ai() {
                        Some(why) => why.text(&facts.run).to_string(),
                        None => team_text::nobody(&facts.run, item, &route),
                    });
                    return Ok(Some(Step::freeze(item, "failed", error)));
                }
                StartCheck::Wait => {}
            }
        }
        if facts.open.is_empty() {
            return Ok(Some(finish_items(facts)));
        }
        Ok(None)
    }

    fn carry_out(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        step: Step,
        visit: &mut Visit<'_>,
    ) -> Result<(), BotsError> {
        let run = &facts.run;
        let now = visit.now.timestamp();
        match step {
            Step::Stuck(_, e) => Err(e),
            Step::AskPlan { problem } => {
                let Some(host) = self.find_bot(&run.host_slug).ok().flatten() else {
                    return self.store_plan(db, run, self.whole_plan(facts)?);
                };
                let team = self.teammates(run)?;
                let named = self.named_bots(run)?;
                let context = self.team_context(db, run);
                let order = TeamTaskOrder {
                    link: DelegatedTaskLink::Plan,
                    title: format!("Plan: {}", run.request),
                    prompt: team_text::plan_prompt(
                        &run.request,
                        &facts.cfg,
                        (&team, &named),
                        &context.text,
                        problem.as_deref(),
                    ),
                    coding: false,
                    mode: None,
                    confirm: self.plan_confirmation(&host, run),
                    after_channel_text: context.channel_text || facts.has_channel_text(),
                    mock_key: "plan",
                    bot: &host,
                    route: None,
                };
                match self.order_team_task(db, facts, order, visit) {
                    Err(e) if self.host_cannot(db, run, &e, now) => {
                        self.store_plan(db, run, self.whole_plan(facts)?)
                    }
                    other => other.map_err(later),
                }
            }
            Step::AskSummary => {
                let Some(host) = self.find_bot(&run.host_slug).ok().flatten() else {
                    return end_run(db, run, separate_answers(facts, true));
                };
                let order = TeamTaskOrder {
                    link: DelegatedTaskLink::Synthesis,
                    title: format!("Summary: {}", run.request),
                    prompt: team_text::synthesis_prompt(run),
                    coding: false,
                    mode: None,
                    confirm: None,
                    after_channel_text: facts.has_channel_text(),
                    mock_key: "synthesis",
                    bot: &host,
                    route: None,
                };
                match self.order_team_task(db, facts, order, visit) {
                    Err(e) if self.host_cannot(db, run, &e, now) => {
                        end_run(db, run, separate_answers(facts, true))
                    }
                    other => other.map_err(later),
                }
            }
            Step::Plan { items, strangers } => {
                self.store_plan(db, run, items)?;
                self.open_run(db, &run.id, &strangers)
            }
            Step::Open => self.open_run(db, &run.id, &BTreeSet::new()),
            Step::StartItem(item_id, start) => self.start_item(db, facts, item_id, *start, visit),
            Step::CloseAttempt(item, attempt, judged, cool) => {
                db.finish_attempt(item, attempt, judged.outcome, judged.code.as_deref(), cool)?;
                Ok(())
            }
            Step::Freeze {
                item,
                state,
                result,
                error,
                judge,
            } => {
                if let Some(found) = judge.and_then(|task| acceptance_of(db, task)) {
                    db.set_item_acceptance(item, found)?;
                }
                db.snapshot_item_result(item, state, result.as_deref(), error.as_deref())?;
                Ok(())
            }
            Step::AskOwner(item, question) => {
                db.set_item_owner_question(item, Some(question))?;
                Ok(())
            }
            Step::Reopen(item, attempt) => {
                db.reopen_item(item, attempt)?;
                Ok(())
            }
            Step::CutOff(cuts) => {
                for cut in cuts {
                    let why = cut.why.text(run);
                    if let Some(task) = cut.task {
                        // Fails when the task has just finished; then its result counts.
                        let cancelled = db.cancel_task(task, Some(why))?;
                        (visit.announce)(TaskActivityEvent::Cancelled(cancelled));
                    }
                    if let Some(attempt) = cut.attempt {
                        let code = Some(if cut.why == reason::NO_TIME {
                            code::NO_TIME
                        } else {
                            code::CANCELLED
                        });
                        db.finish_attempt(cut.item, attempt, AttemptOutcome::Owner, code, None)?;
                    }
                    db.snapshot_item_result(cut.item, cut.state, None, Some(why))?;
                }
                Ok(())
            }
            Step::ToSummary => {
                let next = DelegationState::Synthesizing;
                db.update_delegation_state(&run.id, run.state, next, None, None)?;
                Ok(())
            }
            Step::End {
                state: DelegationState::Cancelled,
                error,
                ..
            } => {
                // Through the common path, which also says when files may have changed.
                self.cancel_team_run(&run.id, error.as_deref())?;
                Ok(())
            }
            end @ Step::End { .. } => end_run(db, run, end),
        }
    }

    /// The request as one piece of work, for want of a plan.
    fn whole_plan(&self, facts: &RunFacts) -> Result<Vec<NewDelegationItem>, BotsError> {
        let mut named = self.named_bots(&facts.run)?;
        named.truncate(usize::from(facts.cfg.max_items));
        Ok(team_text::whole_request(&facts.run.request, &named))
    }

    /// The bots the owner named that can work now.
    fn named_bots(&self, run: &DelegationRun) -> Result<Vec<String>, BotsError> {
        let mut named = team_mentions(&run.config, &run.request);
        if !named.is_empty() {
            let team = self.teammates(run)?;
            named.retain(|slug| team.iter().any(|mate| mate.slug == *slug));
        }
        Ok(named)
    }

    fn store_plan(
        &self,
        db: &StateDb,
        run: &DelegationRun,
        items: Vec<NewDelegationItem>,
    ) -> Result<(), BotsError> {
        db.insert_delegation_items(&run.id, &items)?;
        Ok(())
    }

    /// Route every item of a stored plan, for the run card, and let the run start. JEV is
    /// asked here, once for the whole plan.
    fn open_run(
        &self,
        db: &StateDb,
        run_id: &str,
        strangers: &BTreeSet<u32>,
    ) -> Result<(), BotsError> {
        let run = db.require_delegation(run_id)?;
        let picks = self.route_team_plan(&run)?;
        for (item, pick) in run.items.iter().zip(picks) {
            let slug = match &pick.target {
                RouteTarget::Worker(slug) => slug,
                RouteTarget::Host => &run.host_slug,
                RouteTarget::Nobody => continue,
            };
            let mut route = pick.reason;
            if strangers.contains(&item.ordinal) {
                route.flags.push(FLAG_UNKNOWN_SUGGESTION.to_string());
            }
            db.set_item_route(item.id, slug, &route)?;
        }
        let next = if run.config.approval == TeamApproval::Plan {
            DelegationState::AwaitingApproval
        } else {
            DelegationState::Running
        };
        db.update_delegation_state(run_id, DelegationState::Planning, next, None, None)?;
        Ok(())
    }

    fn start_item(
        &self,
        db: &StateDb,
        facts: &RunFacts,
        item_id: i64,
        start: ItemStart,
        visit: &mut Visit<'_>,
    ) -> Result<(), BotsError> {
        let Some(item) = facts.run.items.iter().find(|i| i.id == item_id) else {
            return Ok(());
        };
        let order = TeamTaskOrder {
            link: DelegatedTaskLink::Item {
                item_id,
                lane: &start.lane,
            },
            bot: &start.bot,
            title: item.title.clone(),
            prompt: start.prompt,
            coding: start.coding,
            mode: start.mode,
            confirm: start.confirm,
            after_channel_text: start.after_channel_text,
            mock_key: &start.bot.slug,
            route: Some(&start.route),
        };
        let ordered = self.order_team_task(db, facts, order, visit);
        if let Err(OrderError::Never(_)) = &ordered {
            // This ends the item, so it should say which bot it was for.
            db.set_item_route(item_id, &start.bot.slug, &start.route)?;
        }
        ordered.map_err(later)
    }

    /// The helpers the planner may suggest: everybody who could take work today.
    fn teammates(&self, run: &DelegationRun) -> Result<Vec<Teammate>, BotsError> {
        let mut cfg = stricter_config(&run.config, &self.team_config()?);
        cfg.host_slug = Some(run.host_slug.clone());
        let view = self.team_view(cfg, run.dry_run)?;
        let mut out = Vec::new();
        for worker in &view.cfg.workers {
            let Some(now) = view.now.get(&worker.slug) else {
                continue;
            };
            let Some(bot) = self.find_bot(&worker.slug).ok().flatten() else {
                continue;
            };
            if now.health.state == WorkerState::Blocked {
                continue;
            }
            let or = |own: &str, other: &str| {
                let own = if own.trim().is_empty() { other } else { own };
                own.to_string()
            };
            let mut skills = worker.skills.clone();
            if let Some(role) = view
                .borrowed
                .get(&worker.slug)
                .filter(|_| skills.is_empty())
            {
                skills = jeo_bot_types::team_template(role)
                    .map(|t| t.to_worker().skills)
                    .unwrap_or_default();
            }
            out.push(Teammate {
                slug: worker.slug.clone(),
                title: or(&worker.title, &bot.name),
                use_when: or(&worker.use_when, &bot.description),
                avoid_when: worker.avoid_when.clone(),
                skills,
                may_code: now.may_code,
            });
        }
        Ok(out)
    }
}

fn later(e: OrderError) -> BotsError {
    match e {
        OrderError::Later(e) => e,
        OrderError::Never(why) => BotsError::InvalidArg(why),
    }
}

/// What to do about an item whose task has ended, or whose dependency did not finish.
fn harvest(db: &StateDb, facts: &RunFacts, item: &DelegationItem) -> Option<Step> {
    if item.ask_owner.is_some() {
        return None;
    }
    let Some(task) = facts.task(item.task_id) else {
        // Not started. An item cannot do without the result it was planned to use.
        let run = &facts.run;
        let mut needs = run
            .items
            .iter()
            .filter(|i| item.depends_on.contains(&i.ordinal));
        let broken = needs.find(|i| !facts.open.contains(&i.id) && i.state != "done")?;
        let why = team_text::skipped_for(run, broken);
        return Some(Step::freeze(item, "skipped", why));
    };
    if !task.state.is_terminal() {
        return None;
    }
    let Some(attempt) = facts.last_attempt(item) else {
        let why = reason::NOT_RECORDED.text(&facts.run);
        return Some(Step::freeze(item, "failed", why));
    };
    let Some(outcome) = attempt.outcome else {
        let failure = failure_code_of(db, task.id);
        let judged = judge(task, &item.prompt, failure.as_deref());
        let cool = cool_until(&judged, &attempt.lane, Utc::now().timestamp());
        return Some(Step::CloseAttempt(item.id, attempt.attempt, judged, cool));
    };
    // From here on the stored outcome decides, also after a restart.
    let code = attempt.code.as_deref().unwrap_or("");
    let error = |fallback: Reason| {
        let own = task.error_text.clone().filter(|e| !e.trim().is_empty());
        own.unwrap_or_else(|| fallback.text(&facts.run).to_string())
    };
    Some(match outcome {
        // The sample text of the test run is no result.
        _ if code == code::DRY_RUN_CONFIRMED => {
            Step::freeze(item, "cancelled", reason::DRY_RUN.text(&facts.run))
        }
        AttemptOutcome::Ok => Step::Freeze {
            item: item.id,
            state: "done",
            result: task.result_text.clone(),
            error: None,
            judge: Some(task.id),
        },
        AttemptOutcome::Owner if code == code::NO_TIME => {
            Step::freeze(item, "failed", reason::NO_TIME.text(&facts.run))
        }
        AttemptOutcome::Owner if code == code::CANCELLED_AT_WORK => {
            let error = error(reason::CANCELLED);
            let error = team_text::cancelled_with_changes(&facts.run, Some(&error));
            Step::freeze(item, "cancelled", error)
        }
        AttemptOutcome::Owner => Step::freeze(item, "cancelled", error(reason::CANCELLED)),
        AttemptOutcome::Uncertain => Step::AskOwner(item.id, OwnerQuestion::OutcomeUnknown),
        AttemptOutcome::BadResult | AttemptOutcome::Unavailable => {
            let counts = |a: &&DelegationAttempt| {
                let of = facts.run.items.iter().find(|i| i.id == a.item_id);
                of.is_some_and(|i| a.attempt > i.cleared_attempts)
            };
            let counted: Vec<_> = facts.attempts.iter().filter(counts).collect();
            let own = counted.iter().filter(|a| a.item_id == item.id).count();
            let may_help = match code {
                code::NOT_ALLOWED | code::NO_FOLDER => false,
                // For file changes there is often no other bot, and then the reason would be
                // lost.
                code::NOT_STARTED => task.execution_options.role != Some(AgentRole::Coding),
                _ => true,
            };
            let again = may_help
                && may_retry(
                    outcome,
                    false,
                    own as u32,
                    facts.cfg.max_retries,
                    counted.len() as u32,
                    facts.run.items.len() as u32,
                );
            if again {
                Step::Reopen(item.id, attempt.attempt)
            } else {
                let error = match code {
                    code::ECHO => error(reason::ECHO),
                    code::EMPTY => error(reason::EMPTY),
                    // The task itself has only words for a log.
                    code::RECOVERED => reason::RECOVERED.text(&facts.run).to_string(),
                    _ => error(reason::NO_ANSWER),
                };
                Step::freeze(item, "failed", error)
            }
        }
    })
}

/// Close an item nobody confirmed or answered for a day.
fn give_up_waiting(item: &DelegationItem) -> Cut {
    let unknown = item.ask_owner == Some(OwnerQuestion::OutcomeUnknown);
    let parked = item.task_id.filter(|_| item.ask_owner.is_none());
    Cut {
        item: item.id,
        task: parked,
        attempt: parked.map(|_| item.attempt),
        state: if unknown { "failed" } else { "skipped" },
        why: if unknown {
            reason::UNKNOWN
        } else {
            reason::NOT_CONFIRMED
        },
    }
}

/// Take an item out of a run without time. Coding work that is running stays: it ends by its
/// own timeout, and then the owner is asked.
fn cut_for_time(facts: &RunFacts, item: &DelegationItem) -> Option<Cut> {
    // "Try again" was the owner's word, so this limit does not count for it.
    if item.ask_owner.is_some() || item.owner_retry {
        return None;
    }
    let task = facts.task(item.task_id);
    let is_coding = |t: &TaskRecord| t.execution_options.role == Some(AgentRole::Coding);
    if task.is_some_and(|t| t.state == TaskState::Running && is_coding(t)) {
        return None;
    }
    Some(Cut {
        item: item.id,
        task: task.map(|t| t.id),
        attempt: task.map(|_| item.attempt),
        state: if item.attempt > 0 {
            "failed"
        } else {
            "skipped"
        },
        why: reason::NO_TIME,
    })
}

/// Every item has its outcome: answer, or let the host sum up first.
/// What the owner must know at the end of a run.
fn leftovers(facts: &RunFacts) -> team_text::Leftovers {
    let left = team_text::leftovers(&facts.run, &facts.attempts);
    if had_no_plan(facts) {
        left.with_note(team_text::no_plan(&facts.run))
    } else {
        left
    }
}

/// The host was asked for a plan and gave none that could be used, so the whole request was
/// done in one piece.
fn had_no_plan(facts: &RunFacts) -> bool {
    let run = &facts.run;
    let is_whole = run.items.iter().all(|i| i.prompt == run.request)
        && run.items.iter().any(|i| i.state == "done");
    let plans = facts.tasks_of(DelegationTaskKind::Plan);
    is_whole
        && plans.last().is_some_and(|task| {
            let reply = task.result_text.as_deref().unwrap_or("");
            let plan = team_text::parse_plan(reply, &facts.cfg);
            let is_used = matches!(plan, Ok(PlanReply::Items { items, .. })
                if items.iter().all(|i| i.prompt == run.request));
            task.state != TaskState::Done || !is_used
        })
}

fn finish_items(facts: &RunFacts) -> Step {
    let run = &facts.run;
    let left = leftovers(facts);
    let done = run.items.iter().filter(|i| i.state == "done").count();
    match run.items.as_slice() {
        // The bot's own words, unchanged. What JeoBts has to say goes next to them.
        [only] if done == 1 => Step::End {
            state: DelegationState::Done,
            result: only.result.clone(),
            error: left.beside_answer(),
        },
        items if done == 0 => {
            if items.iter().all(|i| i.state == "cancelled") {
                let at_work = Some(code::CANCELLED_AT_WORK);
                let is_dry = |i: &DelegationItem| {
                    let error = i.error.as_deref();
                    error.is_some_and(|e| reason::DRY_RUN.is(e))
                };
                let why = if facts.attempts.iter().any(|a| a.code.as_deref() == at_work) {
                    reason::ALL_CANCELLED_AT_WORK
                } else if items.iter().all(is_dry) {
                    reason::DRY_RUN
                } else {
                    reason::ALL_CANCELLED
                };
                return Step::end(DelegationState::Cancelled, why.text(run));
            }
            // In words for the owner; the technical error stays with the item.
            Step::end(DelegationState::Failed, left.footer())
        }
        _ if done > 1 && run.config.synthesize => Step::ToSummary,
        _ => separate_answers(facts, false),
    }
}

/// The answers of the bots one after the other, with JeoBts' own lines at the end.
fn separate_answers(facts: &RunFacts, summary_failed: bool) -> Step {
    let run = &facts.run;
    let footer = leftovers(facts).footer();
    let note = summary_failed.then(|| team_text::summary_failed(run).to_string());
    let after = [note.unwrap_or_default(), footer];
    let after: Vec<String> = after.into_iter().filter(|s| !s.is_empty()).collect();
    let after = after.join("\n\n");
    let answers = team_text::joined_answers(run, after.chars().count() + 2);
    Step::answer(team_text::with_footer(&answers, &after))
}

fn next_summary_step(facts: &RunFacts, visit: &Visit<'_>) -> Option<Step> {
    let tasks = facts.tasks_of(DelegationTaskKind::Synthesis);
    let ask = || facts.has_slot(visit).then_some(Step::AskSummary);
    let Some(task) = tasks.last() else {
        return ask();
    };
    match task.state {
        TaskState::Queued | TaskState::Running | TaskState::NeedsConfirm => None,
        _ if ended_with_jeobts(task) && tasks.len() < MAX_HOST_TASKS => ask(),
        TaskState::Done => {
            let text = task.result_text.as_deref().unwrap_or("");
            if team_text::answer_problem(&task.prompt, "", text).is_some() {
                return Some(separate_answers(facts, true));
            }
            let footer = leftovers(facts).footer();
            Some(Step::answer(team_text::with_footer(text, &footer)))
        }
        _ => Some(separate_answers(facts, true)),
    }
}

/// Trouble that is over no longer needs a word. Every step that ends or moves a run removes
/// the note of the run itself, and a start that of its item.
fn take_notes_back(db: &StateDb, facts: &RunFacts, stuck: &BTreeSet<i64>) -> Result<(), BotsError> {
    if facts.run.error.is_some() {
        db.note_run_trouble(&facts.run.id, None, None)?;
    }
    let idle = facts.open_items().filter(|i| i.task_id.is_none());
    for item in idle.filter(|i| i.error.is_some() && !stuck.contains(&i.id)) {
        db.note_run_trouble(&facts.run.id, Some(item.id), None)?;
    }
    Ok(())
}

fn end_run(db: &StateDb, run: &DelegationRun, end: Step) -> Result<(), BotsError> {
    let Step::End {
        state,
        result,
        error,
    } = end
    else {
        return Ok(());
    };
    db.update_delegation_state(
        &run.id,
        run.state,
        state,
        result.as_deref(),
        error.as_deref(),
    )?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests;
