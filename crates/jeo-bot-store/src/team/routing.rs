//! What team routing needs from the store on top of runs and items: the attempt log, work
//! time, questions to the owner, and the limits checked when a team task is claimed.

use super::{delegation_not_found, require_in_roster, table_has_column, touch_run};
use crate::{now_iso, StateDb, StoreError};
use chrono::Utc;
use jeo_bot_policy::redact_and_collapse_single_line;
use jeo_bot_types::{
    Acceptance, AgentRole, AttemptOutcome, DelegationAttempt, DelegationState, ItemAction,
    OwnerQuestion, RouteReason, TaskExecutionOptions, HOST_TARGET, MAX_LIVE_TEAM_TASKS,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// How many attempts per worker its health is computed from.
pub const RECENT_ATTEMPTS_PER_WORKER: usize = 20;
/// State of an item that waits for an answer to its `ask_owner` question.
pub const ITEM_NEEDS_OWNER: &str = "needs_owner";
const WORK_TICK_SECS: i64 = 5;
const WORK_TICK_MAX_SECS: i64 = 10;

const ATTEMPT_COLUMNS: &str =
    "delegation_id, item_id, attempt, worker_slug, lane, task_id, started_at, ended_at, outcome,
     code, cool_until";

/// Safe to run twice, because a preview build may have stopped halfway.
pub(crate) fn create_v10_schema(conn: &Connection) -> Result<(), StoreError> {
    for (table, column, definition) in [
        ("delegations", "gate_json", "TEXT"),
        ("delegations", "work_secs", "INTEGER NOT NULL DEFAULT 0"),
        ("delegations", "work_at", "INTEGER"),
        (
            "delegation_items",
            "done_when_json",
            "TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "delegation_items",
            "acceptance",
            "TEXT CHECK (acceptance IN ('holds','does_not_hold','unverified'))",
        ),
        (
            "delegation_items",
            "ask_owner",
            "TEXT CHECK (ask_owner IN ('outcome_unknown','no_worker'))",
        ),
        ("delegation_items", "owner_worker", "TEXT"),
        (
            "delegation_items",
            "cleared_attempts",
            "INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        if !table_has_column(conn, table, column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delegation_attempts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            delegation_id TEXT NOT NULL REFERENCES delegations(id) ON DELETE CASCADE,
            item_id INTEGER NOT NULL REFERENCES delegation_items(id) ON DELETE CASCADE,
            attempt INTEGER NOT NULL,
            worker_slug TEXT NOT NULL,
            lane TEXT NOT NULL,
            task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
            started_at INTEGER NOT NULL,
            ended_at INTEGER,
            outcome TEXT CHECK (outcome IN ('ok','bad_result','unavailable','owner','uncertain')),
            code TEXT,
            cool_until INTEGER,
            UNIQUE (item_id, attempt)
        );
        CREATE INDEX IF NOT EXISTS idx_delegation_attempts_worker
            ON delegation_attempts(worker_slug, id);",
    )?;
    Ok(())
}

/// Safe to run twice, like the step before it.
pub(crate) fn create_v11_schema(conn: &Connection) -> Result<(), StoreError> {
    for (table, column, definition) in [
        ("delegations", "chat_json", "TEXT"),
        (
            "delegation_items",
            "owner_retry",
            "INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        if !table_has_column(conn, table, column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    Ok(())
}

/// What a team run adds to the conversation of its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunExchange {
    pub run_id: String,
    pub request: String,
    pub result: Option<String>,
    pub state: DelegationState,
    pub created_at: String,
    pub dry_run: bool,
}

/// A team task that is queued or running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTeamTask {
    pub run_id: String,
    pub bot_slug: String,
    /// Waits for a free slot; otherwise it is running.
    pub queued: bool,
    /// The task does an item; otherwise it plans or sums up.
    pub is_item: bool,
    /// The group the item was routed through, if any.
    pub pool: Option<String>,
}

/// Which queued team tasks may start now. The limits are checked again when a task is
/// claimed, because the owner can confirm a parked one long after it was created.
pub(crate) struct TeamClaimGate {
    full: bool,
    /// Workspaces of the running coding tasks, as far as the tasks name one.
    coding_in: Vec<Option<String>>,
}

impl TeamClaimGate {
    pub(crate) fn load(conn: &Connection) -> Result<Self, StoreError> {
        let mut stmt =
            conn.prepare("SELECT delegation_id, options_json FROM tasks WHERE state = 'running'")?;
        let running: Vec<(Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let team_tasks = running.iter().filter(|(run, _)| run.is_some()).count();
        Ok(Self {
            full: team_tasks >= MAX_LIVE_TEAM_TASKS as usize,
            coding_in: running
                .iter()
                .filter_map(|(_, options)| coding_workspace(options.as_deref()))
                .collect(),
        })
    }

    pub(crate) fn allows(&self, options_json: Option<&str>) -> bool {
        // Paths compare by component, so a trailing slash makes no difference.
        let same = |a: &Option<String>, b: &Option<String>| {
            a.as_deref().map(Path::new) == b.as_deref().map(Path::new)
        };
        !self.full
            && coding_workspace(options_json)
                .is_none_or(|wanted| !self.coding_in.iter().any(|busy| same(busy, &wanted)))
    }
}

/// The `workspace_override` of a coding task, or `None` for any other task.
fn coding_workspace(options_json: Option<&str>) -> Option<Option<String>> {
    serde_json::from_str::<TaskExecutionOptions>(options_json?)
        .ok()
        .filter(|o| o.role == Some(AgentRole::Coding))
        .map(|o| o.workspace_override)
}

/// Team tasks that use an executor slot now or will take the next free one.
pub(super) fn live_team_tasks(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM tasks
         WHERE delegation_id IS NOT NULL AND state IN ('queued','running')",
        [],
        |r| r.get(0),
    )?)
}

impl StateDb {
    /// Team tasks that use an executor slot now or will take the next free one, over all runs.
    pub fn list_live_team_tasks(&self) -> Result<Vec<LiveTeamTask>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.delegation_id, t.bot_slug, i.id IS NOT NULL, i.route_json,
                    t.state = 'queued'
             FROM tasks t LEFT JOIN delegation_items i ON i.task_id = t.id
             WHERE t.delegation_id IS NOT NULL AND t.state IN ('queued','running')
             ORDER BY t.id",
        )?;
        let rows = stmt.query_map([], |r| {
            let route: Option<String> = r.get(3)?;
            let route = route.and_then(|s| serde_json::from_str::<RouteReason>(&s).ok());
            Ok(LiveTeamTask {
                run_id: r.get(0)?,
                bot_slug: r.get(1)?,
                queued: r.get(4)?,
                is_item: r.get(2)?,
                pool: route.and_then(|r| r.pool),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Close an attempt. Returns `false` when it was closed already; the first outcome stays.
    /// `cool_until` (Unix seconds) keeps new items off the attempt's lane until then.
    pub fn finish_attempt(
        &self,
        item_id: i64,
        attempt: u32,
        outcome: AttemptOutcome,
        code: Option<&str>,
        cool_until: Option<i64>,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE delegation_attempts
             SET ended_at = ?3, outcome = ?4, code = ?5, cool_until = ?6
             WHERE item_id = ?1 AND attempt = ?2 AND ended_at IS NULL",
            params![
                item_id,
                attempt,
                Utc::now().timestamp(),
                outcome.as_str(),
                code.map(redact_and_collapse_single_line),
                cool_until
            ],
        )?;
        Ok(changed > 0)
    }

    /// The latest attempts of every worker, newest first, without dry runs. This is what a
    /// worker's health is computed from.
    pub fn recent_attempts(
        &self,
        limit_per_worker: usize,
    ) -> Result<Vec<DelegationAttempt>, StoreError> {
        self.attempts(
            &format!(
                "SELECT {ATTEMPT_COLUMNS} FROM (
                    SELECT a.*, ROW_NUMBER() OVER (
                        PARTITION BY a.worker_slug ORDER BY a.id DESC
                    ) AS age
                    FROM delegation_attempts a JOIN delegations d ON d.id = a.delegation_id
                    WHERE NOT d.dry_run
                 ) WHERE age <= ?1 ORDER BY id DESC"
            ),
            params![i64::try_from(limit_per_worker).unwrap_or(i64::MAX)],
        )
    }

    /// Every attempt of one run, oldest first.
    pub fn list_delegation_attempts(
        &self,
        run_id: &str,
    ) -> Result<Vec<DelegationAttempt>, StoreError> {
        self.attempts(
            &format!(
                "SELECT {ATTEMPT_COLUMNS} FROM delegation_attempts
                 WHERE delegation_id = ?1 ORDER BY id"
            ),
            params![run_id],
        )
    }

    fn attempts(
        &self,
        sql: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<DelegationAttempt>, StoreError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(args, map_attempt_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Queued and running tasks per bot, direct chats included.
    pub fn active_tasks_by_bot(&self) -> Result<BTreeMap<String, u32>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT bot_slug, COUNT(*) FROM tasks
             WHERE state IN ('queued','running') GROUP BY bot_slug",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Count work time of a run; call it while one of the run's tasks is running, as often as
    /// convenient. `now` is in Unix seconds. Each call adds the time since the last one that
    /// counted, at most 10 s, so pauses and laptop sleep stay out, and nothing when that was
    /// less than 5 s ago, so two processes never count the same time twice. Returns the total.
    pub fn add_run_work_time(&self, run_id: &str, now: i64) -> Result<u64, StoreError> {
        let (total, last) = self.run_work_time(run_id)?;
        // A plain read first: most calls come too early and need no write lock.
        if last.is_some_and(|at| now - at < WORK_TICK_SECS) {
            return Ok(total);
        }
        self.conn.execute(
            "UPDATE delegations
             SET work_secs = work_secs + COALESCE(MIN(?2 - work_at, ?3), 0), work_at = ?2
             WHERE id = ?1 AND (work_at IS NULL OR ?2 - work_at >= ?4)",
            params![run_id, now, WORK_TICK_MAX_SECS, WORK_TICK_SECS],
        )?;
        Ok(self.run_work_time(run_id)?.0)
    }

    /// Work time counted so far, in seconds.
    pub fn run_work_secs(&self, run_id: &str) -> Result<u64, StoreError> {
        Ok(self.run_work_time(run_id)?.0)
    }

    fn run_work_time(&self, run_id: &str) -> Result<(u64, Option<i64>), StoreError> {
        self.conn
            .query_row(
                "SELECT work_secs, work_at FROM delegations WHERE id = ?1",
                params![run_id],
                |r| Ok((r.get::<_, i64>(0)?.max(0) as u64, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| delegation_not_found(run_id))
    }

    /// Ask the owner about an item, or take the question back. A compare-and-swap: returns
    /// `false` when that is already the case, the item is still at work or finished, or its
    /// run has ended.
    pub fn set_item_owner_question(
        &self,
        item_id: i64,
        question: Option<OwnerQuestion>,
    ) -> Result<bool, StoreError> {
        self.set_item_label(
            item_id,
            "UPDATE delegation_items SET ask_owner = ?2, updated_at = ?3
             WHERE id = ?1 AND ask_owner IS NOT ?2 AND final_state IS NULL
               AND delegation_id IN (SELECT id FROM delegations
                                     WHERE state NOT IN ('done','failed','cancelled'))
               AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id = delegation_items.task_id
                               AND t.state IN ('queued','running','needs_confirm'))",
            question.map(OwnerQuestion::as_str),
        )
    }

    /// Items of a run whose outcome is not frozen yet. An item can look finished, because its
    /// task is, and still be open: nobody has judged the result.
    pub fn unfrozen_item_ids(&self, run_id: &str) -> Result<BTreeSet<i64>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM delegation_items WHERE delegation_id = ?1 AND final_state IS NULL",
        )?;
        let ids = stmt.query_map(params![run_id], |r| r.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    /// Put an item whose attempt ended without a usable result back to `waiting`, so that it
    /// can be routed again. A compare-and-swap on the attempt: returns `false` when the item
    /// has moved on, still runs or is frozen.
    pub fn reopen_item(&self, item_id: i64, attempt: u32) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_reopen_item", |conn| {
            let run = self.require_run_of_item(item_id)?;
            let changed = conn.execute(
                "UPDATE delegation_items SET task_id = NULL, updated_at = ?3
                 WHERE id = ?1 AND attempt = ?2 AND task_id IS NOT NULL AND final_state IS NULL
                   AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id = delegation_items.task_id
                                   AND t.state IN ('queued','running','needs_confirm'))",
                params![item_id, attempt, ts],
            )? > 0;
            if changed {
                touch_run(conn, &run.id, &ts)?;
            }
            Ok(changed)
        })
    }

    /// The team runs of a chat session that began before `before`, newest first, as one
    /// exchange each. A run that is still open has no result yet.
    pub fn list_session_run_exchanges(
        &self,
        session_id: &str,
        before: &str,
        limit: usize,
    ) -> Result<Vec<RunExchange>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT request_text, result_text, state, created_at, dry_run, id FROM delegations
             WHERE session_id = ?1 AND created_at < ?2
             ORDER BY created_at DESC, rowid DESC LIMIT ?3",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![session_id, before, limit], |r| {
            let state: String = r.get(2)?;
            Ok(RunExchange {
                request: r.get(0)?,
                result: r.get(1)?,
                state: DelegationState::parse(&state).unwrap_or(DelegationState::Failed),
                created_at: r.get(3)?,
                dry_run: r.get(4)?,
                run_id: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Whether a run was given text of people in a channel, itself or through one of its tasks.
    pub fn run_has_channel_text(&self, run_id: &str) -> Result<bool, StoreError> {
        let mut tasks = self.list_delegation_tasks(run_id)?.into_iter();
        Ok(self.delegation_chat(run_id)?.channel_text
            || tasks.any(|t| t.execution_options.has_channel_text()))
    }

    /// Record whether an item's result meets its checks. Returns whether that changed anything.
    pub fn set_item_acceptance(
        &self,
        item_id: i64,
        acceptance: Acceptance,
    ) -> Result<bool, StoreError> {
        self.set_item_label(
            item_id,
            "UPDATE delegation_items SET acceptance = ?2, updated_at = ?3
             WHERE id = ?1 AND acceptance IS NOT ?2",
            Some(acceptance.as_str()),
        )
    }

    /// Store the owner's correction, "Should have been ...". The slug must be on the run's
    /// roster; `host` and the host's own slug are both stored as `host`. Works on finished
    /// runs too and re-runs nothing.
    pub fn set_item_owner_worker(&self, item_id: i64, slug: &str) -> Result<(), StoreError> {
        let run = self.require_run_of_item(item_id)?;
        let slug = if slug == HOST_TARGET || slug == run.host_slug {
            HOST_TARGET
        } else {
            require_in_roster(&run, slug)?;
            slug
        };
        self.set_item_label(
            item_id,
            "UPDATE delegation_items SET owner_worker = ?2, updated_at = ?3
             WHERE id = ?1 AND owner_worker IS NOT ?2",
            Some(slug),
        )?;
        Ok(())
    }

    fn set_item_label(
        &self,
        item_id: i64,
        sql: &str,
        value: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_set_item_label", |conn| {
            let run = self.require_run_of_item(item_id)?;
            let changed = conn.execute(sql, params![item_id, value, ts])? > 0;
            if changed {
                touch_run(conn, &run.id, &ts)?;
            }
            Ok(changed)
        })
    }

    /// Carry out the owner's answer to an item's question. Fails with `Conflict` unless the
    /// item is waiting for one, so the second of two clicks changes nothing.
    ///
    /// `Retry` puts the item back to `waiting` without a worker: the coordinator routes it
    /// again, `cleared_attempts` tells it which attempts no longer count, and `owner_retry`
    /// that the owner wants it although the run may have no time left.
    pub fn resolve_item_question(
        &self,
        item_id: i64,
        action: ItemAction,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_resolve_item_question", |conn| {
            let run = self.require_run_of_item(item_id)?;
            let waiting = run
                .items
                .iter()
                .find(|i| i.id == item_id && i.state == ITEM_NEEDS_OWNER)
                .filter(|_| run.state == DelegationState::Running);
            let Some(item) = waiting else {
                return Err(StoreError::Conflict(format!(
                    "this item of team run '{}' is not waiting for you",
                    run.id
                )));
            };
            match action {
                ItemAction::Done => {
                    if item.ask_owner != Some(OwnerQuestion::OutcomeUnknown) {
                        return Err(StoreError::InvalidArg(
                            "nothing has run for this item yet, so it cannot be marked as done"
                                .to_string(),
                        ));
                    }
                    let output = item.result.as_deref().filter(|r| !r.trim().is_empty());
                    self.set_item_acceptance(item_id, Acceptance::Unverified)?;
                    self.snapshot_item_result(
                        item_id,
                        "done",
                        Some(output.unwrap_or("Confirmed by you")),
                        None,
                    )?;
                }
                ItemAction::Retry => {
                    conn.execute(
                        "UPDATE delegation_items
                         SET task_id = NULL, worker_slug = NULL, acceptance = NULL,
                             cleared_attempts = attempt, owner_retry = 1
                         WHERE id = ?1",
                        params![item_id],
                    )?;
                }
                ItemAction::Stop => {
                    let error = item.error.as_deref().unwrap_or("left unfinished by you");
                    self.snapshot_item_result(
                        item_id,
                        "failed",
                        item.result.as_deref(),
                        Some(error),
                    )?;
                }
            }
            conn.execute(
                "UPDATE delegation_items SET ask_owner = NULL, updated_at = ?2 WHERE id = ?1",
                params![item_id, ts],
            )?;
            touch_run(conn, &run.id, &ts)
        })
    }
}

fn map_attempt_row(r: &Row<'_>) -> rusqlite::Result<DelegationAttempt> {
    let task_id: Option<i64> = r.get(5)?;
    let outcome: Option<String> = r.get(8)?;
    Ok(DelegationAttempt {
        run_id: r.get(0)?,
        item_id: r.get(1)?,
        attempt: r.get(2)?,
        worker_slug: r.get(3)?,
        lane: r.get(4)?,
        task_id: task_id.and_then(|v| u64::try_from(v).ok()),
        started_at: r.get(6)?,
        ended_at: r.get(7)?,
        outcome: outcome.and_then(|o| AttemptOutcome::parse(&o).ok()),
        code: r.get(9)?,
        cool_until: r.get(10)?,
    })
}
