//! The one thread per executor that moves team runs forward (design section 5).
//!
//! It never waits for a model or for a task: a visit to a run takes milliseconds, and the
//! work itself runs on the executor's threads. Without open runs it only reads the list of
//! open runs now and then.

use crate::team_run::{AdvanceOutcome, Visit};
use crate::{BotOrchestrator, BotsError};
use chrono::Utc;
use jeo_bot_types::{TaskActivityEvent, TaskRecord, TaskState};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

/// Tasks of this executor wake the thread, so looking at the database this often only finds
/// what another process did, and keeps the clocks of running work going.
const POLL_BUSY: Duration = Duration::from_millis(500);
const POLL_IDLE: Duration = Duration::from_secs(2);
/// Longest wait without looking whether the executor is stopping.
const WAIT_SLICE: Duration = Duration::from_millis(500);

/// What the thread needs from the executor it belongs to.
pub(crate) trait Host {
    fn orch(&self) -> &BotOrchestrator;
    /// Everything this executor runs is a dry run.
    fn dry_run(&self) -> bool;
    fn stopping(&self) -> bool;
    /// Executor threads without work.
    fn free_slots(&self) -> usize;
    /// Tell the screens about a new or changed task; a new one is picked up at once.
    fn announce(&self, ev: TaskActivityEvent);
}

/// Whether an event is about a task of a team run.
pub(crate) fn concerns_team(ev: &TaskActivityEvent) -> bool {
    let of_team = |t: &TaskRecord| t.execution_options.delegation.is_some();
    match ev {
        TaskActivityEvent::Submitted(t)
        | TaskActivityEvent::Updated(t)
        | TaskActivityEvent::NeedsConfirm(t)
        | TaskActivityEvent::Completed(t)
        | TaskActivityEvent::Failed(t)
        | TaskActivityEvent::Cancelled(t) => of_team(t),
        TaskActivityEvent::Event(_) => false,
    }
}

/// Body of the thread; returns when the executor stops.
pub(crate) fn run(host: &impl Host) {
    let mut seen = 0;
    while !host.stopping() {
        // A bug in one run must not end the thread, or no run would ever move again.
        let busy = catch_unwind(AssertUnwindSafe(|| tick(host)));
        let pause = match busy {
            Ok(Ok(true)) => POLL_BUSY,
            _ => POLL_IDLE,
        };
        let until = Instant::now() + pause;
        while !host.stopping() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || host.orch().wait_for_team(&mut seen, left.min(WAIT_SLICE)) {
                break;
            }
        }
    }
}

/// Visit every open run once, oldest first. Returns whether one of them has work running.
fn tick(host: &impl Host) -> Result<bool, BotsError> {
    let orch = host.orch();
    let db = orch.home.open_db()?;
    let runs = db.list_active_delegation_ids()?;
    if runs.is_empty() {
        orch.run_team_jev_idle_work();
        return Ok(false);
    }
    let mut moved = false;
    for id in &runs {
        if host.stopping() {
            return Ok(false);
        }
        let now = Utc::now();
        let free_slots = || host.free_slots();
        let mut announce = |ev| host.announce(ev);
        let mut visit = Visit {
            dry_run: host.dry_run(),
            free_slots: &free_slots,
            now,
            announce: &mut announce,
        };
        // Trouble with one run does not hold up the others.
        let visited = catch_unwind(AssertUnwindSafe(|| {
            let tasks = db.list_delegation_tasks(id).unwrap_or_default();
            if tasks.iter().any(|t| t.state == TaskState::Running) {
                let _ = db.add_run_work_time(id, now.timestamp());
            }
            orch.advance_team_run(id, &mut visit)
        }));
        let outcome = visited.unwrap_or_else(|_| {
            let crash = std::io::Error::other("a step of this run crashed");
            orch.visit_failed(id, &crash.into(), now.timestamp())
        });
        moved |= matches!(outcome, Ok(outcome) if outcome != AdvanceOutcome::Idle);
    }
    if !moved {
        orch.run_team_jev_idle_work();
    }
    Ok(!db.list_live_team_tasks()?.is_empty())
}
