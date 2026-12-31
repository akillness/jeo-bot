//! Wave 1 SQLite v6 schema and CRUD operations for managed worktrees,
//! structured orchestration (runs/tasks/workers/agent mail), Items FSM,
//! and daemon automations.

use crate::{now_iso, StateDb, StoreError};
use jeo_bot_policy::{
    check_item_transition, validate_expected_version, ItemPolicyError, ItemTransitionDecision,
};
use jeo_bot_types::{
    AgentMail, AgentMailKind, AutomationKind, AutomationRule, AutomationRun, AutomationStatus,
    EventTriggerSpec, ItemCounts, ItemDetail, ItemEvent, ItemLink, ItemQuestion,
    ItemQuestionAnswer, ItemRecord, ItemState, LivenessVerdict, MailPriority, ManagedWorktree,
    OrchRun, OrchRunStatus, OrchTask, OrchTaskStatus, WorkerDispatch, WorkerDispatchState,
    WorktreePlacement,
};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

pub(crate) const SCHEMA_V6_SQL: &str = "
CREATE TABLE IF NOT EXISTS managed_worktrees (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    repo_root TEXT NOT NULL,
    worktree_path TEXT NOT NULL,
    branch TEXT NOT NULL,
    base_branch TEXT NOT NULL,
    placement TEXT NOT NULL,
    parent_worktree_id TEXT,
    bot_slug TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    setup_ran INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_managed_worktrees_status
    ON managed_worktrees(status, updated_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_managed_worktrees_active_name
    ON managed_worktrees(name) WHERE status = 'active';

CREATE TABLE IF NOT EXISTS orch_runs (
    id TEXT PRIMARY KEY,
    objective TEXT NOT NULL,
    bot_slug TEXT,
    coordinator_id TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_orch_runs_status
    ON orch_runs(status, updated_at DESC);

CREATE TABLE IF NOT EXISTS orch_tasks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES orch_runs(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    prompt TEXT NOT NULL,
    deps_json TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL DEFAULT 'pending',
    delegation_depth INTEGER NOT NULL DEFAULT 0,
    consecutive_start_failures INTEGER NOT NULL DEFAULT 0,
    item_id INTEGER,
    worktree_id TEXT,
    result_summary TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_orch_tasks_run
    ON orch_tasks(run_id, status, updated_at DESC);

CREATE TABLE IF NOT EXISTS worker_dispatches (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES orch_runs(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL REFERENCES orch_tasks(id) ON DELETE CASCADE,
    parent_dispatch_id TEXT,
    delegation_depth INTEGER NOT NULL DEFAULT 0,
    bot_slug TEXT NOT NULL,
    agent TEXT,
    command TEXT NOT NULL,
    worktree_id TEXT,
    worktree_path TEXT NOT NULL,
    item_id INTEGER,
    pid INTEGER,
    pgid INTEGER,
    proc_start_time TEXT,
    state TEXT NOT NULL DEFAULT 'starting',
    liveness TEXT NOT NULL DEFAULT 'unverifiable',
    liveness_reason TEXT,
    exit_code INTEGER,
    stdout_preview TEXT,
    stderr_preview TEXT,
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_worker_dispatches_state
    ON worker_dispatches(state, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_worker_dispatches_wt_state
    ON worker_dispatches(worktree_id, state);
CREATE INDEX IF NOT EXISTS idx_worker_dispatches_item
    ON worker_dispatches(item_id, state);

CREATE TABLE IF NOT EXISTS agent_mail (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT,
    task_id TEXT,
    dispatch_id TEXT,
    item_id INTEGER,
    thread_id TEXT,
    reply_to_id INTEGER,
    from_addr TEXT NOT NULL,
    to_addr TEXT NOT NULL,
    resolved_targets_json TEXT NOT NULL DEFAULT '[]',
    kind TEXT NOT NULL,
    priority TEXT NOT NULL DEFAULT 'normal',
    priority_rank INTEGER NOT NULL DEFAULT 1,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    payload_json TEXT,
    read_at TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_agent_mail_run_prio
    ON agent_mail(run_id, priority_rank DESC, id ASC);
CREATE INDEX IF NOT EXISTS idx_agent_mail_id_desc
    ON agent_mail(id DESC);

CREATE TABLE IF NOT EXISTS items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bot_slug TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    done_means TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'planned',
    assignee TEXT NOT NULL DEFAULT 'bot',
    version INTEGER NOT NULL DEFAULT 1,
    waiting_note TEXT,
    waiting_since TEXT,
    waiting_checkback_sent_at TEXT,
    closed_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    closed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_items_status_updated
    ON items(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_items_bot_status
    ON items(bot_slug, status, updated_at DESC);

CREATE TABLE IF NOT EXISTS item_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    actor TEXT NOT NULL,
    message TEXT NOT NULL,
    payload_json TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_item_events_item_id
    ON item_events(item_id, id ASC);

CREATE TABLE IF NOT EXISTS item_links (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    label TEXT,
    state TEXT NOT NULL DEFAULT 'open',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_item_links_item_id
    ON item_links(item_id, id ASC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_item_links_unique
    ON item_links(item_id, kind, target);

CREATE TABLE IF NOT EXISTS item_questions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    batch_id INTEGER NOT NULL,
    question_index INTEGER NOT NULL,
    prompt TEXT NOT NULL,
    options_json TEXT NOT NULL DEFAULT '[]',
    recommended INTEGER,
    multi INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'open',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_item_questions_item_status
    ON item_questions(item_id, status, batch_id DESC, question_index ASC);

CREATE TABLE IF NOT EXISTS item_question_answers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    question_id INTEGER NOT NULL REFERENCES item_questions(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    selected_options_json TEXT NOT NULL DEFAULT '[]',
    custom_text TEXT,
    actor TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_item_question_answers_item
    ON item_question_answers(item_id, id ASC);

CREATE TABLE IF NOT EXISTS automations (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    cron_expr TEXT,
    every_ms INTEGER,
    precheck_cmd TEXT,
    precheck_timeout_secs INTEGER NOT NULL DEFAULT 60,
    event_trigger_json TEXT,
    once INTEGER NOT NULL DEFAULT 0,
    deadline_at TEXT,
    prompt TEXT NOT NULL,
    item_id INTEGER,
    worktree_id TEXT,
    last_run_at TEXT,
    run_count INTEGER NOT NULL DEFAULT 0,
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    max_failures INTEGER NOT NULL DEFAULT 5,
    pause_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_automations_status_updated
    ON automations(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_automations_item
    ON automations(item_id, status);

CREATE TABLE IF NOT EXISTS automation_runs (
    id TEXT PRIMARY KEY,
    automation_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
    bot_slug TEXT NOT NULL,
    trigger_kind TEXT NOT NULL,
    status TEXT NOT NULL,
    precheck_exit_code INTEGER,
    event_id TEXT,
    output TEXT,
    error TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_automation_runs_auto_started
    ON automation_runs(automation_id, started_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_automation_runs_auto_event_unique
    ON automation_runs(automation_id, event_id)
    WHERE event_id IS NOT NULL AND event_id != '';

PRAGMA user_version = 6;
";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wave1Watermarks {
    pub latest_item_event_id: u64,
    pub latest_mail_id: u64,
    pub automation_runs_count: u64,
    pub workers_updated_at: String,
    pub items_updated_at: String,
    pub automations_updated_at: String,
}

#[derive(Debug, Clone)]
pub struct NewAgentMailInput {
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub dispatch_id: Option<String>,
    pub item_id: Option<u64>,
    pub thread_id: Option<String>,
    pub chat_id: Option<String>,
    pub reply_to_id: Option<u64>,
    pub from_addr: String,
    pub to_addr: String,
    pub resolved_targets: Vec<String>,
    pub kind: AgentMailKind,
    pub priority: MailPriority,
    pub subject: String,
    pub body: String,
    pub payload_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewQuestionInput {
    pub prompt: String,
    pub options: Vec<String>,
    pub recommended: Option<u32>,
    pub multi: bool,
}

fn map_managed_worktree(row: &Row<'_>) -> rusqlite::Result<ManagedWorktree> {
    let placement_s: String = row.get(6)?;
    let setup_i: i64 = row.get(10)?;
    Ok(ManagedWorktree {
        id: row.get(0)?,
        name: row.get(1)?,
        repo_root: row.get(2)?,
        worktree_path: row.get(3)?,
        branch: row.get(4)?,
        base_branch: row.get(5)?,
        placement: WorktreePlacement::from_str(&placement_s).unwrap_or(WorktreePlacement::NewChild),
        parent_worktree_id: row.get(7)?,
        bot_slug: row.get(8)?,
        status: row.get(9)?,
        setup_ran: setup_i != 0,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        parent_bot_slug: row.get(13)?,
    })
}

fn map_orch_run(row: &Row<'_>) -> rusqlite::Result<OrchRun> {
    let st: String = row.get(4)?;
    Ok(OrchRun {
        id: row.get(0)?,
        objective: row.get(1)?,
        bot_slug: row.get(2)?,
        parent_bot_slug: row.get(7)?,
        coordinator_id: row.get(3)?,
        status: OrchRunStatus::from_str(&st).unwrap_or(OrchRunStatus::Active),
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn map_orch_task(row: &Row<'_>) -> rusqlite::Result<OrchTask> {
    let deps_json: String = row.get(4)?;
    let st: String = row.get(5)?;
    let item_id_i: Option<i64> = row.get(8)?;
    Ok(OrchTask {
        id: row.get(0)?,
        run_id: row.get(1)?,
        title: row.get(2)?,
        prompt: row.get(3)?,
        deps: serde_json::from_str(&deps_json).unwrap_or_default(),
        status: OrchTaskStatus::from_str(&st).unwrap_or(OrchTaskStatus::Pending),
        delegation_depth: row.get::<_, i64>(6)?.max(0) as u32,
        consecutive_start_failures: row.get::<_, i64>(7)?.max(0) as u32,
        item_id: item_id_i.filter(|v| *v >= 0).map(|v| v as u64),
        worktree_id: row.get(9)?,
        parent_bot_slug: row.get(13)?,
        result_summary: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn map_worker_dispatch(row: &Row<'_>) -> rusqlite::Result<WorkerDispatch> {
    let st: String = row.get(13)?;
    let lv: String = row.get(14)?;
    let item_id_i: Option<i64> = row.get(10)?;
    let pid_i: Option<i64> = row.get(11)?;
    let pgid_i: Option<i64> = row.get(12)?;
    let exit_i: Option<i64> = row.get(16)?;
    Ok(WorkerDispatch {
        id: row.get(0)?,
        run_id: row.get(1)?,
        task_id: row.get(2)?,
        parent_dispatch_id: row.get(3)?,
        delegation_depth: row.get::<_, i64>(4)?.max(0) as u32,
        bot_slug: row.get(5)?,
        agent: row.get(6)?,
        command: row.get(7)?,
        worktree_id: row.get(8)?,
        worktree_path: row.get(9)?,
        item_id: item_id_i.filter(|v| *v >= 0).map(|v| v as u64),
        pid: pid_i.filter(|v| *v > 0).map(|v| v as u32),
        pgid: pgid_i.filter(|v| *v > 0).map(|v| v as u32),
        proc_start_time: row.get(22)?,
        state: WorkerDispatchState::from_str(&st).unwrap_or(WorkerDispatchState::Starting),
        liveness: LivenessVerdict::from_str(&lv).unwrap_or(LivenessVerdict::Unverifiable),
        liveness_reason: row.get(15)?,
        exit_code: exit_i.map(|v| v as i32),
        stdout_preview: row.get(17)?,
        stderr_preview: row.get(18)?,
        started_at: row.get(19)?,
        updated_at: row.get(20)?,
        finished_at: row.get(21)?,
    })
}

fn map_agent_mail(row: &Row<'_>) -> rusqlite::Result<AgentMail> {
    let resolved_json: String = row.get(9)?;
    let kind_s: String = row.get(10)?;
    let prio_s: String = row.get(11)?;
    let item_i: Option<i64> = row.get(4)?;
    let reply_i: Option<i64> = row.get(6)?;
    Ok(AgentMail {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        run_id: row.get(1)?,
        task_id: row.get(2)?,
        dispatch_id: row.get(3)?,
        item_id: item_i.filter(|v| *v >= 0).map(|v| v as u64),
        thread_id: row.get(5)?,
        reply_to_id: reply_i.filter(|v| *v >= 0).map(|v| v as u64),
        from_addr: row.get(7)?,
        to_addr: row.get(8)?,
        resolved_targets: serde_json::from_str(&resolved_json).unwrap_or_default(),
        kind: AgentMailKind::from_str(&kind_s).unwrap_or(AgentMailKind::Status),
        priority: MailPriority::from_str(&prio_s).unwrap_or(MailPriority::Normal),
        subject: row.get(12)?,
        body: row.get(13)?,
        payload_json: row.get(14)?,
        read_at: row.get(15)?,
        created_at: row.get(16)?,
        chat_id: row.get(17)?,
    })
}

fn map_item(row: &Row<'_>) -> rusqlite::Result<ItemRecord> {
    let st: String = row.get(5)?;
    Ok(ItemRecord {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        bot_slug: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        done_means: row.get(4)?,
        status: ItemState::from_str(&st).unwrap_or(ItemState::Planned),
        assignee: row.get(6)?,
        version: row.get(7)?,
        waiting_note: row.get(8)?,
        waiting_since: row.get(9)?,
        waiting_checkback_sent_at: row.get(10)?,
        closed_reason: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        closed_at: row.get(14)?,
    })
}

fn map_item_event(row: &Row<'_>) -> rusqlite::Result<ItemEvent> {
    Ok(ItemEvent {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        item_id: row.get::<_, i64>(1)?.max(0) as u64,
        kind: row.get(2)?,
        actor: row.get(3)?,
        message: row.get(4)?,
        payload_json: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn map_item_link(row: &Row<'_>) -> rusqlite::Result<ItemLink> {
    Ok(ItemLink {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        item_id: row.get::<_, i64>(1)?.max(0) as u64,
        kind: row.get(2)?,
        target: row.get(3)?,
        label: row.get(4)?,
        state: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn map_item_question(row: &Row<'_>) -> rusqlite::Result<ItemQuestion> {
    let opts_json: String = row.get(5)?;
    let rec_i: Option<i64> = row.get(6)?;
    let multi_i: i64 = row.get(7)?;
    Ok(ItemQuestion {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        item_id: row.get::<_, i64>(1)?.max(0) as u64,
        batch_id: row.get(2)?,
        question_index: row.get::<_, i64>(3)?.max(0) as u32,
        prompt: row.get(4)?,
        options: serde_json::from_str(&opts_json).unwrap_or_default(),
        recommended: rec_i.filter(|v| *v > 0).map(|v| v as u32),
        multi: multi_i != 0,
        status: row.get(8)?,
        created_at: row.get(9)?,
    })
}

fn map_item_answer(row: &Row<'_>) -> rusqlite::Result<ItemQuestionAnswer> {
    let sel_json: String = row.get(3)?;
    Ok(ItemQuestionAnswer {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        question_id: row.get::<_, i64>(1)?.max(0) as u64,
        item_id: row.get::<_, i64>(2)?.max(0) as u64,
        selected_options: serde_json::from_str(&sel_json).unwrap_or_default(),
        custom_text: row.get(4)?,
        actor: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn map_automation(row: &Row<'_>) -> rusqlite::Result<AutomationRule> {
    let kind_s: String = row.get(3)?;
    let status_s: String = row.get(4)?;
    let every_i: Option<i64> = row.get(6)?;
    let ev_json: Option<String> = row.get(9)?;
    let event_trigger: Option<EventTriggerSpec> =
        ev_json.and_then(|s| serde_json::from_str(&s).ok());
    let once_i: i64 = row.get(10)?;
    let item_i: Option<i64> = row.get(13)?;
    Ok(AutomationRule {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        name: row.get(2)?,
        kind: AutomationKind::from_str(&kind_s).unwrap_or(AutomationKind::Schedule),
        status: AutomationStatus::from_str(&status_s).unwrap_or(AutomationStatus::Active),
        cron_expr: row.get(5)?,
        every_ms: every_i.filter(|v| *v >= 0).map(|v| v as u64),
        precheck_cmd: row.get(7)?,
        precheck_timeout_secs: row.get::<_, i64>(8)?.max(1) as u64,
        event_trigger,
        once: once_i != 0,
        deadline_at: row.get(11)?,
        prompt: row.get(12)?,
        item_id: item_i.filter(|v| *v >= 0).map(|v| v as u64),
        worktree_id: row.get(14)?,
        chat_target: row
            .get::<_, Option<String>>(22)?
            .unwrap_or_else(|| "home_chat".to_string()),
        results_to: row
            .get::<_, Option<String>>(23)?
            .unwrap_or_else(|| "chat".to_string()),
        last_run_at: row.get(15)?,
        run_count: row.get::<_, i64>(16)?.max(0) as u64,
        consecutive_failures: row.get::<_, i64>(17)?.max(0) as u32,
        max_failures: row.get::<_, i64>(18)?.max(1) as u32,
        pause_reason: row.get(19)?,
        created_at: row.get(20)?,
        updated_at: row.get(21)?,
    })
}

fn map_automation_run(row: &Row<'_>) -> rusqlite::Result<AutomationRun> {
    let code_i: Option<i64> = row.get(5)?;
    Ok(AutomationRun {
        id: row.get(0)?,
        automation_id: row.get(1)?,
        bot_slug: row.get(2)?,
        trigger_kind: row.get(3)?,
        status: row.get(4)?,
        precheck_exit_code: code_i.map(|v| v as i32),
        event_id: row.get(6)?,
        output: row.get(7)?,
        error: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

impl StateDb {
    /// Idempotent upgrade for existing v6 DBs created before Pass 2 schema refinements
    /// (H5 partial unique index, H7 `proc_start_time`, M1 link upsert index, L2 event dedupe index).
    /// N11: gated behind persistent `state_meta` marker `'wave1_v6_enhancements_v1' = '1'` so
    /// subsequent DB opens do a single read-only PK lookup with zero write transactions.
    pub(crate) fn ensure_v6_enhancements(&self) -> Result<(), StoreError> {
        let already_done = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = 'wave1_v6_enhancements_v1'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|v| v == "1");
        if already_done {
            return Ok(());
        }
        self.with_savepoint("sp_ensure_v6_enhancements", |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS state_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );",
            )?;
            let inner_done = conn
                .query_row(
                    "SELECT value FROM state_meta WHERE key = 'wave1_v6_enhancements_v1'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .is_some_and(|v| v == "1");
            if inner_done {
                return Ok(());
            }
            // H5: replace table-level UNIQUE on managed_worktrees.name with partial unique index.
            let wt_sql: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'managed_worktrees'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(sql) = wt_sql {
                if sql.contains("name TEXT NOT NULL UNIQUE") {
                    conn.execute_batch(
                        "CREATE TABLE managed_worktrees_new (
                            id TEXT PRIMARY KEY,
                            name TEXT NOT NULL,
                            repo_root TEXT NOT NULL,
                            worktree_path TEXT NOT NULL,
                            branch TEXT NOT NULL,
                            base_branch TEXT NOT NULL,
                            placement TEXT NOT NULL,
                            parent_worktree_id TEXT,
                            bot_slug TEXT,
                            status TEXT NOT NULL DEFAULT 'active',
                            setup_ran INTEGER NOT NULL DEFAULT 0,
                            created_at TEXT NOT NULL,
                            updated_at TEXT NOT NULL
                        );
                        INSERT INTO managed_worktrees_new(
                            id, name, repo_root, worktree_path, branch, base_branch, placement,
                            parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at
                        )
                        SELECT id, name, repo_root, worktree_path, branch, base_branch, placement,
                               parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at
                        FROM managed_worktrees;
                        DROP TABLE managed_worktrees;
                        ALTER TABLE managed_worktrees_new RENAME TO managed_worktrees;
                        CREATE INDEX IF NOT EXISTS idx_managed_worktrees_status
                            ON managed_worktrees(status, updated_at DESC);",
                    )?;
                }
            }
            conn.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_managed_worktrees_active_name
                 ON managed_worktrees(name) WHERE status = 'active';",
            )?;

            // H7: add proc_start_time column to worker_dispatches if missing.
            if !crate::table_has_column(conn, "worker_dispatches", "proc_start_time")? {
                conn.execute_batch(
                    "ALTER TABLE worker_dispatches ADD COLUMN proc_start_time TEXT;",
                )?;
            }

            // M1: deduplicate existing duplicate (item_id, kind, target) rows, keeping latest id,
            // then enforce uniqueness for upsert behavior.
            conn.execute_batch(
                "DELETE FROM item_links
                 WHERE id NOT IN (
                     SELECT MAX(id) FROM item_links GROUP BY item_id, kind, target
                 );
                 CREATE UNIQUE INDEX IF NOT EXISTS idx_item_links_unique
                     ON item_links(item_id, kind, target);",
            )?;

            // L2: deduplicate non-once event runs per (automation_id, event_id), keeping earliest row.
            conn.execute_batch(
                "DELETE FROM automation_runs
                 WHERE event_id IS NOT NULL AND event_id != ''
                   AND rowid NOT IN (
                       SELECT MIN(rowid) FROM automation_runs
                       WHERE event_id IS NOT NULL AND event_id != ''
                       GROUP BY automation_id, event_id
                   );
                 CREATE UNIQUE INDEX IF NOT EXISTS idx_automation_runs_auto_event_unique
                     ON automation_runs(automation_id, event_id)
                     WHERE event_id IS NOT NULL AND event_id != '';",
            )?;
            let ts = now_iso();
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at)
                 VALUES ('wave1_v6_enhancements_v1', '1', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
                params![ts],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Managed Worktrees
    // ------------------------------------------------------------------

    pub fn insert_managed_worktree(&self, wt: &ManagedWorktree) -> Result<(), StoreError> {
        self.with_savepoint("sp_insert_wt", |conn| {
            conn.execute(
                "INSERT INTO managed_worktrees(
                    id, name, repo_root, worktree_path, branch, base_branch, placement,
                    parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at,
                    parent_bot_slug
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    wt.id,
                    wt.name,
                    wt.repo_root,
                    wt.worktree_path,
                    wt.branch,
                    wt.base_branch,
                    wt.placement.as_str(),
                    wt.parent_worktree_id,
                    wt.bot_slug,
                    wt.status,
                    if wt.setup_ran { 1i64 } else { 0i64 },
                    wt.created_at,
                    wt.updated_at,
                    wt.parent_bot_slug.as_deref().or(wt.bot_slug.as_deref()),
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_managed_worktree(
        &self,
        selector: &str,
    ) -> Result<Option<ManagedWorktree>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, repo_root, worktree_path, branch, base_branch, placement,
                        parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at,
                        parent_bot_slug
                 FROM managed_worktrees
                 WHERE id = ?1 OR name = ?1 OR worktree_path = ?1
                 ORDER BY CASE WHEN status = 'active' THEN 0 ELSE 1 END, updated_at DESC
                 LIMIT 1",
                params![selector],
                map_managed_worktree,
            )
            .optional()?)
    }

    pub fn get_active_managed_worktree_by_name(
        &self,
        name: &str,
    ) -> Result<Option<ManagedWorktree>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, repo_root, worktree_path, branch, base_branch, placement,
                        parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at,
                        parent_bot_slug
                 FROM managed_worktrees
                 WHERE name = ?1 AND status = 'active'
                 LIMIT 1",
                params![name],
                map_managed_worktree,
            )
            .optional()?)
    }

    pub fn list_managed_worktrees(
        &self,
        include_removed: bool,
    ) -> Result<Vec<ManagedWorktree>, StoreError> {
        let sql = if include_removed {
            "SELECT id, name, repo_root, worktree_path, branch, base_branch, placement,
                    parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at,
                    parent_bot_slug
             FROM managed_worktrees
             ORDER BY created_at DESC"
        } else {
            "SELECT id, name, repo_root, worktree_path, branch, base_branch, placement,
                    parent_worktree_id, bot_slug, status, setup_ran, created_at, updated_at,
                    parent_bot_slug
             FROM managed_worktrees
             WHERE status = 'active'
             ORDER BY created_at DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map([], map_managed_worktree)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_managed_worktree_status(&self, id: &str, status: &str) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_wt_status", |conn| {
            conn.execute(
                "UPDATE managed_worktrees SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![status, ts, id],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Orchestration Runs / Tasks / Worker Dispatches
    // ------------------------------------------------------------------

    pub fn insert_orch_run(&self, run: &OrchRun) -> Result<(), StoreError> {
        self.with_savepoint("sp_insert_orch_run", |conn| {
            conn.execute(
                "INSERT INTO orch_runs(id, objective, bot_slug, coordinator_id, status, created_at, updated_at, parent_bot_slug)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    run.id,
                    run.objective,
                    run.bot_slug,
                    run.coordinator_id,
                    run.status.as_str(),
                    run.created_at,
                    run.updated_at,
                    run.parent_bot_slug.as_deref().or(run.bot_slug.as_deref()),
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_orch_run(&self, id: &str) -> Result<Option<OrchRun>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, objective, bot_slug, coordinator_id, status, created_at, updated_at, parent_bot_slug
                 FROM orch_runs WHERE id = ?1",
                params![id],
                map_orch_run,
            )
            .optional()?)
    }

    pub fn list_orch_runs(&self, limit: usize) -> Result<Vec<OrchRun>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, objective, bot_slug, coordinator_id, status, created_at, updated_at, parent_bot_slug
             FROM orch_runs ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.max(1) as i64], map_orch_run)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn insert_orch_task(&self, task: &OrchTask) -> Result<(), StoreError> {
        let deps_json = serde_json::to_string(&task.deps).unwrap_or_else(|_| "[]".to_string());
        self.with_savepoint("sp_insert_orch_task", |conn| {
            conn.execute(
                "INSERT INTO orch_tasks(
                    id, run_id, title, prompt, deps_json, status, delegation_depth,
                    consecutive_start_failures, item_id, worktree_id, result_summary,
                    created_at, updated_at, parent_bot_slug
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    task.id,
                    task.run_id,
                    task.title,
                    task.prompt,
                    deps_json,
                    task.status.as_str(),
                    task.delegation_depth as i64,
                    task.consecutive_start_failures as i64,
                    task.item_id.map(|v| v as i64),
                    task.worktree_id,
                    task.result_summary,
                    task.created_at,
                    task.updated_at,
                    task.parent_bot_slug,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_orch_task(&self, id: &str) -> Result<Option<OrchTask>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, run_id, title, prompt, deps_json, status, delegation_depth,
                        consecutive_start_failures, item_id, worktree_id, result_summary,
                        created_at, updated_at, parent_bot_slug
                 FROM orch_tasks WHERE id = ?1",
                params![id],
                map_orch_task,
            )
            .optional()?)
    }

    pub fn list_orch_tasks(&self, run_id: Option<&str>) -> Result<Vec<OrchTask>, StoreError> {
        let rows = if let Some(rid) = run_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, run_id, title, prompt, deps_json, status, delegation_depth,
                        consecutive_start_failures, item_id, worktree_id, result_summary,
                        created_at, updated_at, parent_bot_slug
                 FROM orch_tasks WHERE run_id = ?1 ORDER BY created_at ASC",
            )?;
            let rows = stmt
                .query_map(params![rid], map_orch_task)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, run_id, title, prompt, deps_json, status, delegation_depth,
                        consecutive_start_failures, item_id, worktree_id, result_summary,
                        created_at, updated_at, parent_bot_slug
                 FROM orch_tasks ORDER BY created_at DESC LIMIT 200",
            )?;
            let rows = stmt
                .query_map([], map_orch_task)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        Ok(rows)
    }

    pub fn update_orch_task_status_and_failures(
        &self,
        id: &str,
        status: OrchTaskStatus,
        consecutive_start_failures: u32,
        result_summary: Option<&str>,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_orch_task", |conn| {
            conn.execute(
                "UPDATE orch_tasks
                 SET status = ?1, consecutive_start_failures = ?2, result_summary = COALESCE(?3, result_summary), updated_at = ?4
                 WHERE id = ?5",
                params![
                    status.as_str(),
                    consecutive_start_failures as i64,
                    result_summary,
                    ts,
                    id,
                ],
            )?;
            Ok(())
        })
    }

    pub fn insert_worker_dispatch(&self, w: &WorkerDispatch) -> Result<(), StoreError> {
        self.with_savepoint("sp_insert_worker", |conn| {
            conn.execute(
                "INSERT INTO worker_dispatches(
                    id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                    command, worktree_id, worktree_path, item_id, pid, pgid, proc_start_time, state,
                    liveness, liveness_reason, exit_code, stdout_preview, stderr_preview,
                    started_at, updated_at, finished_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    w.id,
                    w.run_id,
                    w.task_id,
                    w.parent_dispatch_id,
                    w.delegation_depth as i64,
                    w.bot_slug,
                    w.agent,
                    w.command,
                    w.worktree_id,
                    w.worktree_path,
                    w.item_id.map(|v| v as i64),
                    w.pid.map(|v| v as i64),
                    w.pgid.map(|v| v as i64),
                    w.proc_start_time,
                    w.state.as_str(),
                    w.liveness.as_str(),
                    w.liveness_reason,
                    w.exit_code.map(|v| v as i64),
                    w.stdout_preview,
                    w.stderr_preview,
                    w.started_at,
                    w.updated_at,
                    w.finished_at,
                ],
            )?;
            Ok(())
        })
    }

    /// N5: atomically checks active-worker exclusivity on `w.task_id` and inserts `w`
    /// inside the same `BEGIN IMMEDIATE` transaction (unless `force_supersede` is true).
    pub fn insert_worker_dispatch_exclusive(
        &self,
        w: &WorkerDispatch,
        force_supersede: bool,
    ) -> Result<Result<(), Vec<String>>, StoreError> {
        self.with_savepoint("sp_insert_worker_excl", |conn| {
            if !force_supersede {
                let mut stmt = conn.prepare(
                    "SELECT id FROM worker_dispatches
                     WHERE task_id = ?1 AND state IN ('starting', 'running')
                     ORDER BY started_at ASC",
                )?;
                let active_ids = stmt
                    .query_map(params![w.task_id], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                if !active_ids.is_empty() {
                    return Ok(Err(active_ids));
                }
            }
            conn.execute(
                "INSERT INTO worker_dispatches(
                    id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                    command, worktree_id, worktree_path, item_id, pid, pgid, proc_start_time, state,
                    liveness, liveness_reason, exit_code, stdout_preview, stderr_preview,
                    started_at, updated_at, finished_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    w.id,
                    w.run_id,
                    w.task_id,
                    w.parent_dispatch_id,
                    w.delegation_depth as i64,
                    w.bot_slug,
                    w.agent,
                    w.command,
                    w.worktree_id,
                    w.worktree_path,
                    w.item_id.map(|v| v as i64),
                    w.pid.map(|v| v as i64),
                    w.pgid.map(|v| v as i64),
                    w.proc_start_time,
                    w.state.as_str(),
                    w.liveness.as_str(),
                    w.liveness_reason,
                    w.exit_code.map(|v| v as i64),
                    w.stdout_preview,
                    w.stderr_preview,
                    w.started_at,
                    w.updated_at,
                    w.finished_at,
                ],
            )?;
            Ok(Ok(()))
        })
    }

    pub fn update_worker_dispatch_started(
        &self,
        id: &str,
        pid: u32,
        pgid: u32,
        proc_start_time: Option<&str>,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_worker_started", |conn| {
            conn.execute(
                "UPDATE worker_dispatches
                 SET pid = ?1, pgid = ?2, proc_start_time = ?3,
                     state = 'running', liveness = 'live', liveness_reason = 'process_alive',
                     updated_at = ?4
                 WHERE id = ?5",
                params![pid as i64, pgid as i64, proc_start_time, ts, id],
            )?;
            Ok(())
        })
    }

    pub fn get_worker_dispatch(&self, id: &str) -> Result<Option<WorkerDispatch>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                        command, worktree_id, worktree_path, item_id, pid, pgid, state, liveness,
                        liveness_reason, exit_code, stdout_preview, stderr_preview,
                        started_at, updated_at, finished_at, proc_start_time
                 FROM worker_dispatches WHERE id = ?1",
                params![id],
                map_worker_dispatch,
            )
            .optional()?)
    }

    pub fn list_worker_dispatches(
        &self,
        run_id: Option<&str>,
    ) -> Result<Vec<WorkerDispatch>, StoreError> {
        let rows = if let Some(rid) = run_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                        command, worktree_id, worktree_path, item_id, pid, pgid, state, liveness,
                        liveness_reason, exit_code, stdout_preview, stderr_preview,
                        started_at, updated_at, finished_at, proc_start_time
                 FROM worker_dispatches WHERE run_id = ?1 ORDER BY started_at DESC",
            )?;
            let rows = stmt
                .query_map(params![rid], map_worker_dispatch)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                        command, worktree_id, worktree_path, item_id, pid, pgid, state, liveness,
                        liveness_reason, exit_code, stdout_preview, stderr_preview,
                        started_at, updated_at, finished_at, proc_start_time
                 FROM worker_dispatches ORDER BY started_at DESC LIMIT 200",
            )?;
            let rows = stmt
                .query_map([], map_worker_dispatch)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        Ok(rows)
    }

    pub fn list_active_workers_for_task(
        &self,
        task_id: &str,
    ) -> Result<Vec<WorkerDispatch>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, task_id, parent_dispatch_id, delegation_depth, bot_slug, agent,
                    command, worktree_id, worktree_path, item_id, pid, pgid, state, liveness,
                    liveness_reason, exit_code, stdout_preview, stderr_preview,
                    started_at, updated_at, finished_at, proc_start_time
             FROM worker_dispatches
             WHERE task_id = ?1 AND state IN ('starting', 'running')
             ORDER BY started_at ASC",
        )?;
        let rows = stmt
            .query_map(params![task_id], map_worker_dispatch)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_live_workers_for_worktree(
        &self,
        wt_id_or_path: &str,
    ) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM worker_dispatches
             WHERE (worktree_id = ?1 OR worktree_path = ?1)
               AND state IN ('starting', 'running')
             ORDER BY started_at ASC",
        )?;
        let rows = stmt
            .query_map(params![wt_id_or_path], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_live_workers_for_worktree_id_and_path(
        &self,
        wt_id: Option<&str>,
        wt_path: Option<&str>,
    ) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM worker_dispatches
             WHERE state IN ('starting', 'running')
               AND (
                   (?1 IS NOT NULL AND worktree_id = ?1)
                   OR (?2 IS NOT NULL AND worktree_path = ?2)
               )
             ORDER BY started_at ASC",
        )?;
        let rows = stmt
            .query_map(params![wt_id, wt_path], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_worker_dispatch_runtime(
        &self,
        id: &str,
        state: WorkerDispatchState,
        liveness: LivenessVerdict,
        liveness_reason: Option<&str>,
        exit_code: Option<i32>,
        stdout_preview: Option<&str>,
        stderr_preview: Option<&str>,
        finished_at: Option<&str>,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_worker", |conn| {
            conn.execute(
                "UPDATE worker_dispatches
                 SET state = ?1,
                     liveness = ?2,
                     liveness_reason = ?3,
                     exit_code = COALESCE(?4, exit_code),
                     stdout_preview = COALESCE(?5, stdout_preview),
                     stderr_preview = COALESCE(?6, stderr_preview),
                     finished_at = COALESCE(?7, finished_at),
                     updated_at = ?8
                 WHERE id = ?9",
                params![
                    state.as_str(),
                    liveness.as_str(),
                    liveness_reason,
                    exit_code.map(|v| v as i64),
                    stdout_preview,
                    stderr_preview,
                    finished_at,
                    ts,
                    id,
                ],
            )?;
            Ok(())
        })
    }

    /// Atomically finalize an active (`starting` or `running`) worker dispatch.
    /// Returns `Ok(true)` iff this caller transitioned the row from active to terminal
    /// (`changes() == 1`), ensuring side effects (mail, task status, failure counters)
    /// execute strictly once even under concurrent pollers/reapers/stop requests.
    #[allow(clippy::too_many_arguments)]
    pub fn finalize_worker_dispatch_if_active(
        &self,
        id: &str,
        state: WorkerDispatchState,
        liveness: LivenessVerdict,
        liveness_reason: Option<&str>,
        exit_code: Option<i32>,
        stdout_preview: Option<&str>,
        stderr_preview: Option<&str>,
        finished_at: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_finalize_worker", |conn| {
            let changed = conn.execute(
                "UPDATE worker_dispatches
                 SET state = ?1,
                     liveness = ?2,
                     liveness_reason = ?3,
                     exit_code = COALESCE(?4, exit_code),
                     stdout_preview = COALESCE(?5, stdout_preview),
                     stderr_preview = COALESCE(?6, stderr_preview),
                     finished_at = COALESCE(?7, finished_at),
                     updated_at = ?8
                 WHERE id = ?9 AND state IN ('starting', 'running')",
                params![
                    state.as_str(),
                    liveness.as_str(),
                    liveness_reason,
                    exit_code.map(|v| v as i64),
                    stdout_preview,
                    stderr_preview,
                    finished_at,
                    ts,
                    id,
                ],
            )?;
            Ok(changed == 1)
        })
    }

    // ------------------------------------------------------------------
    // Agent Mail
    // ------------------------------------------------------------------

    pub fn insert_agent_mail(&self, input: &NewAgentMailInput) -> Result<AgentMail, StoreError> {
        let ts = now_iso();
        let resolved_json =
            serde_json::to_string(&input.resolved_targets).unwrap_or_else(|_| "[]".to_string());
        let rank = input.priority.rank() as i64;
        self.with_savepoint("sp_insert_mail", |conn| {
            conn.execute(
                "INSERT INTO agent_mail(
                    run_id, task_id, dispatch_id, item_id, thread_id, reply_to_id,
                    from_addr, to_addr, resolved_targets_json, kind, priority, priority_rank,
                    subject, body, payload_json, created_at, chat_id
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    input.run_id,
                    input.task_id,
                    input.dispatch_id,
                    input.item_id.map(|v| v as i64),
                    input.thread_id,
                    input.reply_to_id.map(|v| v as i64),
                    input.from_addr,
                    input.to_addr,
                    resolved_json,
                    input.kind.as_str(),
                    input.priority.as_str(),
                    rank,
                    input.subject,
                    input.body,
                    input.payload_json,
                    ts,
                    input.chat_id,
                ],
            )?;
            let id = conn.last_insert_rowid() as u64;
            Ok(AgentMail {
                id,
                run_id: input.run_id.clone(),
                task_id: input.task_id.clone(),
                dispatch_id: input.dispatch_id.clone(),
                item_id: input.item_id,
                thread_id: input.thread_id.clone(),
                chat_id: input.chat_id.clone(),
                reply_to_id: input.reply_to_id,
                from_addr: input.from_addr.clone(),
                to_addr: input.to_addr.clone(),
                resolved_targets: input.resolved_targets.clone(),
                kind: input.kind,
                priority: input.priority,
                subject: input.subject.clone(),
                body: input.body.clone(),
                payload_json: input.payload_json.clone(),
                read_at: None,
                created_at: ts,
            })
        })
    }

    pub fn get_agent_mail(&self, id: u64) -> Result<Option<AgentMail>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, run_id, task_id, dispatch_id, item_id, thread_id, reply_to_id,
                        from_addr, to_addr, resolved_targets_json, kind, priority,
                        subject, body, payload_json, read_at, created_at, chat_id
                 FROM agent_mail WHERE id = ?1",
                params![id as i64],
                map_agent_mail,
            )
            .optional()?)
    }

    pub fn list_agent_mail(
        &self,
        run_id: Option<&str>,
        to_filter: Option<&str>,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMail>, StoreError> {
        let mut clauses = Vec::new();
        let mut bind_vals: Vec<String> = Vec::new();
        if let Some(rid) = run_id {
            clauses.push(format!("run_id = ?{}", bind_vals.len() + 1));
            bind_vals.push(rid.to_string());
        }
        if let Some(to) = to_filter {
            let idx = bind_vals.len() + 1;
            clauses.push(format!(
                "(to_addr = ?{idx} OR resolved_targets_json LIKE ?{})",
                idx + 1
            ));
            bind_vals.push(to.to_string());
            bind_vals.push(format!("%\"{to}\"%"));
        }
        if unread_only {
            clauses.push("read_at IS NULL".to_string());
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let lim_idx = bind_vals.len() + 1;
        let sql = format!(
            "SELECT id, run_id, task_id, dispatch_id, item_id, thread_id, reply_to_id,
                    from_addr, to_addr, resolved_targets_json, kind, priority,
                    subject, body, payload_json, read_at, created_at, chat_id
             FROM agent_mail
             {where_sql}
             ORDER BY priority_rank DESC, id DESC
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut dyn_params: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(bind_vals.len() + 1);
        for v in &bind_vals {
            dyn_params.push(v);
        }
        let lim = limit.max(1) as i64;
        dyn_params.push(&lim);
        let rows = stmt
            .query_map(dyn_params.as_slice(), map_agent_mail)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ------------------------------------------------------------------
    // Items FSM, Events, Links, Multi-Question Decision Cards
    // ------------------------------------------------------------------

    pub fn create_item(
        &self,
        bot_slug: &str,
        title: &str,
        status: ItemState,
        description: &str,
        done_means: &str,
        assignee: &str,
    ) -> Result<ItemRecord, StoreError> {
        let ts = now_iso();
        let waiting_since = (status == ItemState::Waiting).then(|| ts.clone());
        let closed_at = status.is_terminal().then(|| ts.clone());
        self.with_savepoint("sp_create_item", |conn| {
            conn.execute(
                "INSERT INTO items(
                    bot_slug, title, description, done_means, status, assignee, version,
                    waiting_since, created_at, updated_at, closed_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?8, ?9)",
                params![
                    bot_slug,
                    title,
                    description,
                    done_means,
                    status.as_str(),
                    assignee,
                    waiting_since,
                    ts,
                    closed_at,
                ],
            )?;
            let id = conn.last_insert_rowid() as u64;
            conn.execute(
                "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                 VALUES (?1, 'made', ?2, ?3, ?4)",
                params![
                    id as i64,
                    format!("bot:{bot_slug}"),
                    format!("Created item: {title}"),
                    ts
                ],
            )?;
            Ok(ItemRecord {
                id,
                bot_slug: bot_slug.to_string(),
                title: title.to_string(),
                description: description.to_string(),
                done_means: done_means.to_string(),
                status,
                assignee: assignee.to_string(),
                version: 1,
                waiting_note: None,
                waiting_since,
                waiting_checkback_sent_at: None,
                closed_reason: None,
                created_at: ts.clone(),
                updated_at: ts,
                closed_at,
            })
        })
    }

    pub fn get_item(&self, id: u64) -> Result<Option<ItemRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, title, description, done_means, status, assignee, version,
                        waiting_note, waiting_since, waiting_checkback_sent_at, closed_reason,
                        created_at, updated_at, closed_at
                 FROM items WHERE id = ?1",
                params![id as i64],
                map_item,
            )
            .optional()?)
    }

    pub fn list_items(
        &self,
        bot_slug: Option<&str>,
        status: Option<ItemState>,
        limit: usize,
    ) -> Result<Vec<ItemRecord>, StoreError> {
        let mut clauses = Vec::new();
        let mut binds: Vec<String> = Vec::new();
        if let Some(slug) = bot_slug {
            clauses.push(format!("bot_slug = ?{}", binds.len() + 1));
            binds.push(slug.to_string());
        }
        if let Some(st) = status {
            clauses.push(format!("status = ?{}", binds.len() + 1));
            binds.push(st.as_str().to_string());
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let lim_idx = binds.len() + 1;
        let sql = format!(
            "SELECT id, bot_slug, title, description, done_means, status, assignee, version,
                    waiting_note, waiting_since, waiting_checkback_sent_at, closed_reason,
                    created_at, updated_at, closed_at
             FROM items
             {where_sql}
             ORDER BY CASE status
                 WHEN 'needs_you' THEN 0
                 WHEN 'working' THEN 1
                 WHEN 'waiting' THEN 2
                 WHEN 'planned' THEN 3
                 WHEN 'done' THEN 4
                 ELSE 5
             END, updated_at DESC, id DESC
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut dyn_params: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(binds.len() + 1);
        for v in &binds {
            dyn_params.push(v);
        }
        let lim = limit.max(1) as i64;
        dyn_params.push(&lim);
        let rows = stmt
            .query_map(dyn_params.as_slice(), map_item)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn item_counts(&self) -> Result<ItemCounts, StoreError> {
        let mut counts = ItemCounts::default();
        let mut stmt = self
            .conn
            .prepare("SELECT status, COUNT(*) FROM items GROUP BY status")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (st, c) = row?;
            let cu = c.max(0) as usize;
            counts.total += cu;
            match st.as_str() {
                "planned" => counts.planned = cu,
                "working" => counts.working = cu,
                "waiting" => counts.waiting = cu,
                "needs_you" => counts.needs_you = cu,
                "done" => counts.done = cu,
                "canceled" => counts.canceled = cu,
                _ => {}
            }
        }
        Ok(counts)
    }

    pub fn get_item_detail(&self, id: u64) -> Result<Option<ItemDetail>, StoreError> {
        let Some(item) = self.get_item(id)? else {
            return Ok(None);
        };
        let events = {
            let mut stmt = self.conn.prepare(
                "SELECT id, item_id, kind, actor, message, payload_json, created_at
                 FROM item_events WHERE item_id = ?1 ORDER BY id ASC",
            )?;
            let rows = stmt
                .query_map(params![id as i64], map_item_event)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let links = {
            let mut stmt = self.conn.prepare(
                "SELECT id, item_id, kind, target, label, state, created_at
                 FROM item_links WHERE item_id = ?1 ORDER BY id ASC",
            )?;
            let rows = stmt
                .query_map(params![id as i64], map_item_link)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let questions = {
            let mut stmt = self.conn.prepare(
                "SELECT id, item_id, batch_id, question_index, prompt, options_json, recommended,
                        multi, status, created_at
                 FROM item_questions WHERE item_id = ?1 ORDER BY batch_id ASC, question_index ASC",
            )?;
            let rows = stmt
                .query_map(params![id as i64], map_item_question)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let answers = {
            let mut stmt = self.conn.prepare(
                "SELECT id, question_id, item_id, selected_options_json, custom_text, actor, created_at
                 FROM item_question_answers WHERE item_id = ?1 ORDER BY id ASC",
            )?;
            let rows = stmt
                .query_map(params![id as i64], map_item_answer)?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        Ok(Some(ItemDetail {
            item,
            events,
            links,
            questions,
            answers,
        }))
    }

    pub fn append_item_event(
        &self,
        item_id: u64,
        kind: &str,
        actor: &str,
        message: &str,
        payload_json: Option<&str>,
    ) -> Result<ItemEvent, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_item_event", |conn| {
            conn.execute(
                "INSERT INTO item_events(item_id, kind, actor, message, payload_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item_id as i64, kind, actor, message, payload_json, ts],
            )?;
            let id = conn.last_insert_rowid() as u64;
            Ok(ItemEvent {
                id,
                item_id,
                kind: kind.to_string(),
                actor: actor.to_string(),
                message: message.to_string(),
                payload_json: payload_json.map(str::to_string),
                created_at: ts,
            })
        })
    }

    pub fn add_item_link(
        &self,
        item_id: u64,
        kind: &str,
        target: &str,
        label: Option<&str>,
        state: &str,
        actor: &str,
    ) -> Result<ItemLink, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_item_link", |conn| {
            let existing: Option<(i64, Option<String>, String)> = conn
                .query_row(
                    "SELECT id, label, created_at FROM item_links
                     WHERE item_id = ?1 AND kind = ?2 AND target = ?3",
                    params![item_id as i64, kind, target],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            let (id, final_label, created_at, action_msg) =
                if let Some((eid, old_label, cat)) = existing {
                    let merged_label = label.map(str::to_string).or(old_label);
                    conn.execute(
                        "UPDATE item_links SET state = ?1, label = ?2 WHERE id = ?3",
                        params![state, merged_label, eid],
                    )?;
                    (
                        eid as u64,
                        merged_label,
                        cat,
                        format!("Updated link {kind}: {target} ({state})"),
                    )
                } else {
                    let cur_count: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM item_links WHERE item_id = ?1",
                        params![item_id as i64],
                        |r| r.get(0),
                    )?;
                    if cur_count >= jeo_bot_policy::MAX_ITEM_LINKS as i64 {
                        return Err(StoreError::InvalidArg(format!(
                            "item #{item_id} reached MAX_ITEM_LINKS ({})",
                            jeo_bot_policy::MAX_ITEM_LINKS
                        )));
                    }
                    conn.execute(
                        "INSERT INTO item_links(item_id, kind, target, label, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![item_id as i64, kind, target, label, state, ts],
                    )?;
                    (
                        conn.last_insert_rowid() as u64,
                        label.map(str::to_string),
                        ts.clone(),
                        format!("Linked {kind}: {target} ({state})"),
                    )
                };
            conn.execute(
                "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                 VALUES (?1, 'linked', ?2, ?3, ?4)",
                params![item_id as i64, actor, action_msg, ts],
            )?;
            conn.execute(
                "UPDATE items SET updated_at = ?1 WHERE id = ?2",
                params![ts, item_id as i64],
            )?;
            Ok(ItemLink {
                id,
                item_id,
                kind: kind.to_string(),
                target: target.to_string(),
                label: final_label,
                state: state.to_string(),
                created_at,
            })
        })
    }

    pub fn count_item_open_questions(&self, item_id: u64) -> Result<u32, StoreError> {
        let cnt: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM item_questions WHERE item_id = ?1 AND status = 'open'",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        Ok(cnt.max(0) as u32)
    }

    pub fn count_item_close_blockers(&self, item_id: u64) -> Result<(u32, u32, u32), StoreError> {
        let active_workers: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM worker_dispatches
             WHERE item_id = ?1 AND state IN ('starting', 'running')",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        let pending_waits: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM automations
             WHERE item_id = ?1 AND status = 'active' AND (kind = 'wait' OR once = 1)",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        let open_prs: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM item_links
             WHERE item_id = ?1 AND kind = 'pr' AND lower(state) IN ('open', 'draft')",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        Ok((
            active_workers.max(0) as u32,
            pending_waits.max(0) as u32,
            open_prs.max(0) as u32,
        ))
    }

    pub fn item_has_active_wake(&self, item_id: u64) -> Result<bool, StoreError> {
        let cnt: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM automations
             WHERE item_id = ?1 AND status = 'active'",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        let workers: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM worker_dispatches
             WHERE item_id = ?1 AND state IN ('starting', 'running')",
            params![item_id as i64],
            |r| r.get(0),
        )?;
        Ok(cnt > 0 || workers > 0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_item_atomic(
        &self,
        item_id: u64,
        expected_version: Option<i64>,
        new_status: Option<ItemState>,
        waiting_note: Option<&str>,
        waiting_since_override: Option<Option<&str>>,
        closed_reason: Option<&str>,
        comment: Option<&str>,
        actor: &str,
        questions_batch: Option<&[NewQuestionInput]>,
    ) -> Result<ItemRecord, ItemPolicyErrorOrStore> {
        self.update_item_atomic_guarded(
            item_id,
            expected_version,
            new_status,
            waiting_note,
            waiting_since_override,
            false,
            closed_reason,
            comment,
            actor,
            questions_batch,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_item_atomic_guarded(
        &self,
        item_id: u64,
        expected_version: Option<i64>,
        new_status: Option<ItemState>,
        waiting_note: Option<&str>,
        waiting_since_override: Option<Option<&str>>,
        force_close: bool,
        closed_reason: Option<&str>,
        comment: Option<&str>,
        actor: &str,
        questions_batch: Option<&[NewQuestionInput]>,
    ) -> Result<ItemRecord, ItemPolicyErrorOrStore> {
        let ts = now_iso();
        let res = self.with_savepoint("sp_update_item", |conn| {
            let cur = conn
                .query_row(
                    "SELECT id, bot_slug, title, description, done_means, status, assignee, version,
                            waiting_note, waiting_since, waiting_checkback_sent_at, closed_reason,
                            created_at, updated_at, closed_at
                     FROM items WHERE id = ?1",
                    params![item_id as i64],
                    map_item,
                )
                .optional()?
                .ok_or_else(|| StoreError::InvalidArg(format!("item #{item_id} not found")))?;

            if let Err(pe) = validate_expected_version(expected_version, cur.version) {
                return Err(StoreError::Conflict(
                    serde_json::json!({
                        "code": "version_conflict",
                        "expected": match pe {
                            ItemPolicyError::VersionConflict { expected, .. } => expected,
                            _ => cur.version,
                        },
                        "actual": cur.version,
                    })
                    .to_string(),
                ));
            }

            let target_status = new_status.unwrap_or(cur.status);
            if target_status != cur.status {
                match check_item_transition(cur.status, target_status) {
                    ItemTransitionDecision::Allow => {}
                    ItemTransitionDecision::RejectTerminal => {
                        return Err(StoreError::InvalidArg(format!(
                            "item #{item_id} is already terminal ({})",
                            cur.status
                        )));
                    }
                    ItemTransitionDecision::RejectInvalidTransition => {
                        return Err(StoreError::InvalidArg(format!(
                            "invalid item transition {} -> {}",
                            cur.status, target_status
                        )));
                    }
                }
                // H1 + M10: enforce close guard INSIDE the same BEGIN IMMEDIATE transaction.
                if target_status.is_terminal() {
                    let active_workers: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM worker_dispatches
                         WHERE item_id = ?1 AND state IN ('starting', 'running')",
                        params![item_id as i64],
                        |r| r.get(0),
                    )?;
                    let pending_waits: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM automations
                         WHERE item_id = ?1 AND status = 'active' AND (kind = 'wait' OR once = 1)",
                        params![item_id as i64],
                        |r| r.get(0),
                    )?;
                    let open_prs: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM item_links
                         WHERE item_id = ?1 AND kind = 'pr' AND lower(state) IN ('open', 'draft')",
                        params![item_id as i64],
                        |r| r.get(0),
                    )?;
                    if let Err(pe) = jeo_bot_policy::validate_close_guard(
                        active_workers.max(0) as u32,
                        pending_waits.max(0) as u32,
                        open_prs.max(0) as u32,
                        force_close,
                        closed_reason,
                    ) {
                        return Err(match pe {
                            ItemPolicyError::CloseBlocked {
                                active_workers,
                                pending_waits,
                                open_prs,
                            } => StoreError::Conflict(
                                serde_json::json!({
                                    "code": "close_blocked",
                                    "active_workers": active_workers,
                                    "pending_waits": pending_waits,
                                    "open_prs": open_prs,
                                    "message": "pass --force --reason '...' to override",
                                })
                                .to_string(),
                            ),
                            other => StoreError::InvalidArg(other.to_string()),
                        });
                    }
                }
            }

            let next_version = cur.version + 1;
            let next_waiting_note = if target_status == ItemState::Waiting {
                waiting_note.map(str::to_string).or(cur.waiting_note.clone())
            } else {
                None
            };
            let next_waiting_since = match waiting_since_override {
                Some(ov) => ov.map(str::to_string),
                None if target_status == ItemState::Waiting && cur.status != ItemState::Waiting => {
                    Some(ts.clone())
                }
                None if target_status != ItemState::Waiting => None,
                None => cur.waiting_since.clone(),
            };
            let next_checkback_sent = if target_status == ItemState::Waiting && cur.status == ItemState::Waiting {
                cur.waiting_checkback_sent_at.clone()
            } else {
                None
            };
            let next_closed_reason = if target_status.is_terminal() {
                closed_reason.map(str::to_string).or(cur.closed_reason.clone())
            } else {
                cur.closed_reason.clone()
            };
            let next_closed_at = if target_status.is_terminal() {
                Some(ts.clone())
            } else {
                cur.closed_at.clone()
            };

            conn.execute(
                "UPDATE items
                 SET status = ?1, version = ?2, waiting_note = ?3, waiting_since = ?4,
                     waiting_checkback_sent_at = ?5, closed_reason = ?6, closed_at = ?7, updated_at = ?8
                 WHERE id = ?9",
                params![
                    target_status.as_str(),
                    next_version,
                    next_waiting_note,
                    next_waiting_since,
                    next_checkback_sent,
                    next_closed_reason,
                    next_closed_at,
                    ts,
                    item_id as i64,
                ],
            )?;

            if let Some(batch) = questions_batch {
                if !batch.is_empty() {
                    // Replace any earlier unanswered batch cleanly.
                    conn.execute(
                        "UPDATE item_questions SET status = 'replaced'
                         WHERE item_id = ?1 AND status = 'open'",
                        params![item_id as i64],
                    )?;
                    let max_batch: i64 = conn.query_row(
                        "SELECT COALESCE(MAX(batch_id), 0) FROM item_questions WHERE item_id = ?1",
                        params![item_id as i64],
                        |r| r.get(0),
                    )?;
                    let next_batch = max_batch + 1;
                    for (idx, q) in batch.iter().enumerate() {
                        let opts_json = serde_json::to_string(&q.options)
                            .unwrap_or_else(|_| "[]".to_string());
                        conn.execute(
                            "INSERT INTO item_questions(
                                item_id, batch_id, question_index, prompt, options_json,
                                recommended, multi, status, created_at
                            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8)",
                            params![
                                item_id as i64,
                                next_batch,
                                idx as i64,
                                q.prompt,
                                opts_json,
                                q.recommended.map(|v| v as i64),
                                if q.multi { 1i64 } else { 0i64 },
                                ts,
                            ],
                        )?;
                    }
                    conn.execute(
                        "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                         VALUES (?1, 'question_batch', ?2, ?3, ?4)",
                        params![
                            item_id as i64,
                            actor,
                            format!("Posted {} decision question(s)", batch.len()),
                            ts
                        ],
                    )?;
                }
            }

            if target_status != cur.status {
                let msg = match closed_reason {
                    Some(r) if !r.trim().is_empty() => {
                        format!("{} -> {} ({})", cur.status, target_status, r.trim())
                    }
                    _ => format!("{} -> {}", cur.status, target_status),
                };
                conn.execute(
                    "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                     VALUES (?1, 'status', ?2, ?3, ?4)",
                    params![item_id as i64, actor, msg, ts],
                )?;
            }

            if let Some(c) = comment.map(str::trim).filter(|s| !s.is_empty()) {
                conn.execute(
                    "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                     VALUES (?1, 'commented', ?2, ?3, ?4)",
                    params![item_id as i64, actor, c, ts],
                )?;
            }

            Ok(ItemRecord {
                id: cur.id,
                bot_slug: cur.bot_slug,
                title: cur.title,
                description: cur.description,
                done_means: cur.done_means,
                status: target_status,
                assignee: cur.assignee,
                version: next_version,
                waiting_note: next_waiting_note,
                waiting_since: next_waiting_since,
                waiting_checkback_sent_at: next_checkback_sent,
                closed_reason: next_closed_reason,
                created_at: cur.created_at,
                updated_at: ts,
                closed_at: next_closed_at,
            })
        });
        res.map_err(ItemPolicyErrorOrStore::Store)
    }

    pub fn record_item_question_answer(
        &self,
        item_id: u64,
        question_id: u64,
        selected_options: &[u32],
        custom_text: Option<&str>,
        actor: &str,
    ) -> Result<(ItemRecord, bool), StoreError> {
        self.record_item_question_answers_batch(
            item_id,
            &[(question_id, selected_options, custom_text)],
            actor,
        )
    }

    /// M11: validate and commit an entire multi-question answer batch inside a single
    /// immediate transaction so any invalid answer rolls back the whole batch cleanly.
    pub fn record_item_question_answers_batch(
        &self,
        item_id: u64,
        answers: &[(u64, &[u32], Option<&str>)],
        actor: &str,
    ) -> Result<(ItemRecord, bool), StoreError> {
        if answers.is_empty() {
            return Err(StoreError::InvalidArg(
                "at least one answer is required".to_string(),
            ));
        }
        let ts = now_iso();
        self.with_savepoint("sp_answer_item_batch", |conn| {
            let mut seen_qids = std::collections::BTreeSet::new();
            let mut validated = Vec::with_capacity(answers.len());
            for &(question_id, selected_options, custom_text) in answers {
                if !seen_qids.insert(question_id) {
                    return Err(StoreError::InvalidArg(format!(
                        "duplicate answer for question #{question_id} in batch"
                    )));
                }
                let q = conn
                    .query_row(
                        "SELECT id, item_id, batch_id, question_index, prompt, options_json,
                                recommended, multi, status, created_at
                         FROM item_questions WHERE id = ?1 AND item_id = ?2",
                        params![question_id as i64, item_id as i64],
                        map_item_question,
                    )
                    .optional()?
                    .ok_or_else(|| {
                        StoreError::InvalidArg(format!(
                            "question #{question_id} not found on item #{item_id}"
                        ))
                    })?;
                if q.status != "open" {
                    return Err(StoreError::InvalidArg(format!(
                        "question #{question_id} is not open (status={})",
                        q.status
                    )));
                }
                if !q.multi && selected_options.len() > 1 {
                    return Err(StoreError::InvalidArg(
                        "single-select question accepts at most one option".to_string(),
                    ));
                }
                for &opt_idx in selected_options {
                    if opt_idx == 0 || (opt_idx as usize) > q.options.len() {
                        return Err(StoreError::InvalidArg(format!(
                            "option index {opt_idx} out of range 1..={}",
                            q.options.len()
                        )));
                    }
                }
                let has_text = custom_text.is_some_and(|t| !t.trim().is_empty());
                if selected_options.is_empty() && !has_text {
                    return Err(StoreError::InvalidArg(
                        "provide at least one --option or --text answer".to_string(),
                    ));
                }
                validated.push((q, selected_options, custom_text));
            }

            for (q, selected_options, custom_text) in validated {
                let sel_json =
                    serde_json::to_string(selected_options).unwrap_or_else(|_| "[]".into());
                conn.execute(
                    "INSERT INTO item_question_answers(question_id, item_id, selected_options_json, custom_text, actor, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![q.id as i64, item_id as i64, sel_json, custom_text, actor, ts],
                )?;
                conn.execute(
                    "UPDATE item_questions SET status = 'answered' WHERE id = ?1",
                    params![q.id as i64],
                )?;
                let summary = if selected_options.is_empty() {
                    custom_text.unwrap_or("").trim().to_string()
                } else {
                    let labels: Vec<String> = selected_options
                        .iter()
                        .filter_map(|i| q.options.get((*i - 1) as usize).cloned())
                        .collect();
                    match custom_text.map(str::trim).filter(|s| !s.is_empty()) {
                        Some(ct) => format!("{} ({ct})", labels.join(", ")),
                        None => labels.join(", "),
                    }
                };
                conn.execute(
                    "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                     VALUES (?1, 'answered', ?2, ?3, ?4)",
                    params![
                        item_id as i64,
                        actor,
                        format!("Q: {} -> A: {summary}", q.prompt),
                        ts
                    ],
                )?;
            }

            let remaining_open: i64 = conn.query_row(
                "SELECT COUNT(*) FROM item_questions WHERE item_id = ?1 AND status = 'open'",
                params![item_id as i64],
                |r| r.get(0),
            )?;
            let mut cur = conn.query_row(
                "SELECT id, bot_slug, title, description, done_means, status, assignee, version,
                        waiting_note, waiting_since, waiting_checkback_sent_at, closed_reason,
                        created_at, updated_at, closed_at
                 FROM items WHERE id = ?1",
                params![item_id as i64],
                map_item,
            )?;
            let all_answered = remaining_open == 0;
            if all_answered && cur.status == ItemState::NeedsYou {
                cur.status = ItemState::Working;
                cur.version += 1;
                cur.updated_at = ts.clone();
                conn.execute(
                    "UPDATE items SET status = 'working', version = ?1, updated_at = ?2 WHERE id = ?3",
                    params![cur.version, ts, item_id as i64],
                )?;
                conn.execute(
                    "INSERT INTO item_events(item_id, kind, actor, message, created_at)
                     VALUES (?1, 'status', ?2, 'needs_you -> working (all questions answered)', ?3)",
                    params![item_id as i64, actor, ts],
                )?;
            } else {
                cur.updated_at = ts.clone();
                conn.execute(
                    "UPDATE items SET updated_at = ?1 WHERE id = ?2",
                    params![ts, item_id as i64],
                )?;
            }
            Ok((cur, all_answered))
        })
    }

    pub fn mark_item_waiting_checkback_sent(
        &self,
        item_id: u64,
        ts: &str,
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_item_cb", |conn| {
            conn.execute(
                "UPDATE items SET waiting_checkback_sent_at = ?1, updated_at = ?1 WHERE id = ?2",
                params![ts, item_id as i64],
            )?;
            Ok(())
        })
    }

    pub fn set_item_waiting_since_for_test(
        &self,
        item_id: u64,
        waiting_since: &str,
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_item_ws_test", |conn| {
            conn.execute(
                "UPDATE items SET waiting_since = ?1 WHERE id = ?2",
                params![waiting_since, item_id as i64],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Wave 1 Automations & Runs
    // ------------------------------------------------------------------

    pub fn insert_automation(&self, rule: &AutomationRule) -> Result<(), StoreError> {
        let ev_json = rule
            .event_trigger
            .as_ref()
            .and_then(|s| serde_json::to_string(s).ok());
        self.with_savepoint("sp_insert_auto", |conn| {
            conn.execute(
                "INSERT INTO automations(
                    id, bot_slug, name, kind, status, cron_expr, every_ms, precheck_cmd,
                    precheck_timeout_secs, event_trigger_json, once, deadline_at, prompt,
                    item_id, worktree_id, last_run_at, run_count, consecutive_failures,
                    max_failures, pause_reason, created_at, updated_at, chat_target, results_to
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
                params![
                    rule.id,
                    rule.bot_slug,
                    rule.name,
                    rule.kind.as_str(),
                    rule.status.as_str(),
                    rule.cron_expr,
                    rule.every_ms.map(|v| v as i64),
                    rule.precheck_cmd,
                    rule.precheck_timeout_secs as i64,
                    ev_json,
                    if rule.once { 1i64 } else { 0i64 },
                    rule.deadline_at,
                    rule.prompt,
                    rule.item_id.map(|v| v as i64),
                    rule.worktree_id,
                    rule.last_run_at,
                    rule.run_count as i64,
                    rule.consecutive_failures as i64,
                    rule.max_failures as i64,
                    rule.pause_reason,
                    rule.created_at,
                    rule.updated_at,
                    rule.chat_target,
                    rule.results_to,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_automation(&self, id: &str) -> Result<Option<AutomationRule>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, name, kind, status, cron_expr, every_ms, precheck_cmd,
                        precheck_timeout_secs, event_trigger_json, once, deadline_at, prompt,
                        item_id, worktree_id, last_run_at, run_count, consecutive_failures,
                        max_failures, pause_reason, created_at, updated_at, chat_target, results_to
                 FROM automations WHERE id = ?1",
                params![id],
                map_automation,
            )
            .optional()?)
    }

    pub fn list_automations(
        &self,
        bot_slug: Option<&str>,
        kind: Option<AutomationKind>,
    ) -> Result<Vec<AutomationRule>, StoreError> {
        let mut clauses = Vec::new();
        let mut binds: Vec<String> = Vec::new();
        if let Some(slug) = bot_slug {
            clauses.push(format!("bot_slug = ?{}", binds.len() + 1));
            binds.push(slug.to_string());
        }
        if let Some(k) = kind {
            clauses.push(format!("kind = ?{}", binds.len() + 1));
            binds.push(k.as_str().to_string());
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT id, bot_slug, name, kind, status, cron_expr, every_ms, precheck_cmd,
                    precheck_timeout_secs, event_trigger_json, once, deadline_at, prompt,
                    item_id, worktree_id, last_run_at, run_count, consecutive_failures,
                    max_failures, pause_reason, created_at, updated_at, chat_target, results_to
             FROM automations {where_sql} ORDER BY updated_at DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut dyn_params: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(binds.len());
        for v in &binds {
            dyn_params.push(v);
        }
        let rows = stmt
            .query_map(dyn_params.as_slice(), map_automation)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_automation_status(
        &self,
        id: &str,
        status: AutomationStatus,
        pause_reason: Option<&str>,
    ) -> Result<Option<AutomationRule>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_set_auto_status", |conn| {
            conn.execute(
                "UPDATE automations SET status = ?1, pause_reason = ?2, updated_at = ?3 WHERE id = ?4",
                params![status.as_str(), pause_reason, ts, id],
            )?;
            Ok(())
        })?;
        self.get_automation(id)
    }

    pub fn remove_automation(&self, id: &str) -> Result<bool, StoreError> {
        self.with_savepoint("sp_rm_auto", |conn| {
            let changed = conn.execute("DELETE FROM automations WHERE id = ?1", params![id])?;
            Ok(changed > 0)
        })
    }

    /// Atomically claims a `--once` / `Wait` automation so concurrent ticks or
    /// duplicate events can fire it at most once.
    pub fn try_claim_once_automation(
        &self,
        id: &str,
        final_status: AutomationStatus,
        reason: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_claim_once_auto", |conn| {
            let changed = conn.execute(
                "UPDATE automations
                 SET status = ?1, pause_reason = ?2, updated_at = ?3
                 WHERE id = ?4 AND status = 'active'",
                params![final_status.as_str(), reason, ts, id],
            )?;
            Ok(changed == 1)
        })
    }

    /// M6: atomically claims a due `Schedule` automation via CAS on `last_run_at`
    /// so concurrent processes fire each due bucket strictly once.
    pub fn try_claim_schedule_automation(
        &self,
        id: &str,
        expected_last_run_at: Option<&str>,
        claim_ts: &str,
    ) -> Result<bool, StoreError> {
        self.with_savepoint("sp_claim_sched_auto", |conn| {
            let changed = match expected_last_run_at {
                Some(prev) => conn.execute(
                    "UPDATE automations
                     SET last_run_at = ?1, updated_at = ?1
                     WHERE id = ?2 AND status = 'active' AND last_run_at = ?3",
                    params![claim_ts, id, prev],
                )?,
                None => conn.execute(
                    "UPDATE automations
                     SET last_run_at = ?1, updated_at = ?1
                     WHERE id = ?2 AND status = 'active' AND last_run_at IS NULL",
                    params![claim_ts, id],
                )?,
            };
            Ok(changed == 1)
        })
    }

    /// L2: checks whether `(automation_id, event_id)` was already recorded.
    pub fn has_automation_seen_event(
        &self,
        automation_id: &str,
        event_id: &str,
    ) -> Result<bool, StoreError> {
        if event_id.trim().is_empty() {
            return Ok(false);
        }
        let exists: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM automation_runs
             WHERE automation_id = ?1 AND event_id = ?2",
            params![automation_id, event_id],
            |r| r.get(0),
        )?;
        Ok(exists > 0)
    }

    /// L2: atomically reserves an event-run row keyed by `(automation_id, event_id)`
    /// so concurrent replayed ingests fire strictly once.
    pub fn try_reserve_automation_event_run(
        &self,
        run: &AutomationRun,
    ) -> Result<bool, StoreError> {
        self.with_savepoint("sp_reserve_auto_ev", |conn| {
            let changed = conn.execute(
                "INSERT OR IGNORE INTO automation_runs(
                    id, automation_id, bot_slug, trigger_kind, status, precheck_exit_code,
                    event_id, output, error, started_at, finished_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    run.id,
                    run.automation_id,
                    run.bot_slug,
                    run.trigger_kind,
                    run.status,
                    run.precheck_exit_code.map(|v| v as i64),
                    run.event_id,
                    run.output,
                    run.error,
                    run.started_at,
                    run.finished_at,
                ],
            )?;
            Ok(changed == 1)
        })
    }

    pub fn finalize_reserved_automation_run(
        &self,
        run: &AutomationRun,
        mark_last_run: bool,
        failure: bool,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_fin_auto_run", |conn| {
            conn.execute(
                "UPDATE automation_runs
                 SET status = ?1, precheck_exit_code = ?2, output = ?3, error = ?4, finished_at = ?5
                 WHERE id = ?6",
                params![
                    run.status,
                    run.precheck_exit_code.map(|v| v as i64),
                    run.output,
                    run.error,
                    run.finished_at,
                    run.id,
                ],
            )?;
            if mark_last_run {
                if failure {
                    conn.execute(
                        "UPDATE automations
                         SET last_run_at = ?1, run_count = run_count + 1,
                             consecutive_failures = consecutive_failures + 1,
                             status = CASE WHEN status = 'active' AND consecutive_failures + 1 >= max_failures THEN 'paused' ELSE status END,
                             pause_reason = CASE WHEN status = 'active' AND consecutive_failures + 1 >= max_failures THEN 'failure_streak' ELSE pause_reason END,
                             updated_at = ?1
                         WHERE id = ?2",
                        params![ts, run.automation_id],
                    )?;
                } else {
                    conn.execute(
                        "UPDATE automations
                         SET last_run_at = ?1, run_count = run_count + 1,
                             consecutive_failures = 0, updated_at = ?1
                         WHERE id = ?2",
                        params![ts, run.automation_id],
                    )?;
                }
            }
            Ok(())
        })
    }

    pub fn record_automation_run(
        &self,
        run: &AutomationRun,
        mark_last_run: bool,
        failure: bool,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_rec_auto_run", |conn| {
            conn.execute(
                "INSERT INTO automation_runs(
                    id, automation_id, bot_slug, trigger_kind, status, precheck_exit_code,
                    event_id, output, error, started_at, finished_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    run.id,
                    run.automation_id,
                    run.bot_slug,
                    run.trigger_kind,
                    run.status,
                    run.precheck_exit_code.map(|v| v as i64),
                    run.event_id,
                    run.output,
                    run.error,
                    run.started_at,
                    run.finished_at,
                ],
            )?;
            if mark_last_run {
                if failure {
                    conn.execute(
                        "UPDATE automations
                         SET last_run_at = ?1, run_count = run_count + 1,
                             consecutive_failures = consecutive_failures + 1,
                             status = CASE WHEN status = 'active' AND consecutive_failures + 1 >= max_failures THEN 'paused' ELSE status END,
                             pause_reason = CASE WHEN status = 'active' AND consecutive_failures + 1 >= max_failures THEN 'failure_streak' ELSE pause_reason END,
                             updated_at = ?1
                         WHERE id = ?2",
                        params![ts, run.automation_id],
                    )?;
                } else {
                    conn.execute(
                        "UPDATE automations
                         SET last_run_at = ?1, run_count = run_count + 1,
                             consecutive_failures = 0, updated_at = ?1
                         WHERE id = ?2",
                        params![ts, run.automation_id],
                    )?;
                }
            } else {
                conn.execute(
                    "UPDATE automations SET last_run_at = ?1, updated_at = ?1 WHERE id = ?2",
                    params![ts, run.automation_id],
                )?;
            }
            Ok(())
        })
    }

    pub fn list_automation_runs(
        &self,
        automation_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRun>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, automation_id, bot_slug, trigger_kind, status, precheck_exit_code,
                    event_id, output, error, started_at, finished_at
             FROM automation_runs
             WHERE automation_id = ?1
             ORDER BY started_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(
                params![automation_id, limit.max(1) as i64],
                map_automation_run,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn wave1_watermarks(&self) -> Wave1Watermarks {
        let latest_item_event_id = self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM item_events", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as u64;
        let latest_mail_id = self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM agent_mail", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as u64;
        let automation_runs_count = self
            .conn
            .query_row("SELECT COUNT(*) FROM automation_runs", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as u64;
        let workers_updated_at = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(updated_at), '') FROM worker_dispatches",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default();
        let items_updated_at = self
            .conn
            .query_row("SELECT COALESCE(MAX(updated_at), '') FROM items", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap_or_default();
        let automations_updated_at = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(updated_at), '') FROM automations",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default();
        Wave1Watermarks {
            latest_item_event_id,
            latest_mail_id,
            automation_runs_count,
            workers_updated_at,
            items_updated_at,
            automations_updated_at,
        }
    }
}

#[derive(Debug)]
pub enum ItemPolicyErrorOrStore {
    Store(StoreError),
}

impl From<ItemPolicyErrorOrStore> for StoreError {
    fn from(value: ItemPolicyErrorOrStore) -> Self {
        match value {
            ItemPolicyErrorOrStore::Store(s) => s,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::fs;

    #[test]
    fn migrate_v5_to_v6_preserves_existing_data_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-store-v6-mig-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE bot_rooms (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL,
                    stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                    max_hops INTEGER NOT NULL DEFAULT 4,
                    max_turns INTEGER NOT NULL DEFAULT 12,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE bot_room_members (
                    room_id TEXT NOT NULL,
                    slug TEXT NOT NULL,
                    stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                    joined_at TEXT NOT NULL,
                    PRIMARY KEY (room_id, slug),
                    FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                );
                CREATE TABLE tasks (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    bot_slug TEXT NOT NULL, title TEXT NOT NULL, prompt TEXT NOT NULL,
                    state TEXT NOT NULL, mode TEXT NOT NULL, provider TEXT, model TEXT,
                    requested_thinking TEXT NOT NULL DEFAULT 'auto',
                    effective_thinking TEXT, thinking_note TEXT,
                    stage TEXT NOT NULL DEFAULT 'queued', route_summary TEXT,
                    fallback_count INTEGER NOT NULL DEFAULT 0, latency_ms INTEGER,
                    result_text TEXT, error_text TEXT, confirm_question TEXT,
                    confirm_options_json TEXT NOT NULL DEFAULT '[]',
                    confirm_choice_index INTEGER, confirm_choice_label TEXT,
                    parent_task_id INTEGER, owner_pid INTEGER, options_json TEXT,
                    kg_episode_id TEXT, created_at TEXT NOT NULL, started_at TEXT,
                    updated_at TEXT NOT NULL, finished_at TEXT
                );
                INSERT INTO bot_rooms(id, name, created_at) VALUES ('r1', 'LegacyRoom', '2026-12-01T00:00:00Z');
                INSERT INTO tasks(bot_slug, title, prompt, state, mode, created_at, updated_at)
                VALUES ('alpha', 'Legacy task', 'hi', 'done', 'auto', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
                PRAGMA user_version = 5;",
            )
            .unwrap();
        }

        let db = StateDb::open(&db_path).unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, crate::SCHEMA_VERSION);
        assert_eq!(db.list_rooms().unwrap().len(), 1);
        assert_eq!(db.list_tasks(None, None, 10).unwrap().len(), 1);

        // Verify new v6 tables operate cleanly
        let item = db
            .create_item(
                "alpha",
                "Wave 1 Item",
                ItemState::Planned,
                "desc",
                "tests pass",
                "bot",
            )
            .unwrap();
        assert_eq!(item.version, 1);
        drop(db);

        // Reopen is idempotent
        let db2 = StateDb::open(&db_path).unwrap();
        let ver2: i64 = db2
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, crate::SCHEMA_VERSION);
        assert_eq!(db2.list_items(None, None, 10).unwrap().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_real_v5_schema_to_v6_preserves_all_tables_and_data() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-store-real-v5-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA foreign_keys = ON;
                CREATE TABLE bot_rooms (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL,
                    stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                    max_hops INTEGER NOT NULL DEFAULT 4,
                    max_turns INTEGER NOT NULL DEFAULT 12,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE bot_room_members (
                    room_id TEXT NOT NULL, slug TEXT NOT NULL,
                    stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                    joined_at TEXT NOT NULL,
                    PRIMARY KEY (room_id, slug),
                    FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                );
                CREATE TABLE bot_room_messages (
                    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                    room_id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL,
                    root_human_seq INTEGER, hop_count INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                );
                CREATE TABLE bot_room_handoffs (
                    id TEXT PRIMARY KEY, room_id TEXT NOT NULL, source_seq INTEGER NOT NULL,
                    to_bot TEXT NOT NULL, root_human_seq INTEGER NOT NULL,
                    hop_count INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'pending',
                    attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT,
                    created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                    UNIQUE (room_id, source_seq, to_bot),
                    FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                );
                CREATE TABLE bot_automations (
                    id TEXT PRIMARY KEY, slug TEXT NOT NULL, name TEXT NOT NULL,
                    schedule_kind TEXT NOT NULL, cron_expr TEXT, every_ms INTEGER,
                    once_at TEXT, prompt TEXT NOT NULL,
                    delivery_mode TEXT NOT NULL DEFAULT 'on_change',
                    delivery_target TEXT, enabled INTEGER NOT NULL DEFAULT 1,
                    pause_reason TEXT, consecutive_failures INTEGER NOT NULL DEFAULT 0,
                    max_failures INTEGER NOT NULL DEFAULT 5,
                    last_run_at TEXT, last_output_hash TEXT,
                    pending_due_at TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                );
                CREATE TABLE bot_automation_runs (
                    id TEXT PRIMARY KEY, rule_id TEXT NOT NULL, slug TEXT NOT NULL,
                    status TEXT NOT NULL, output TEXT, output_hash TEXT,
                    delivered INTEGER NOT NULL DEFAULT 0, delivery_status TEXT,
                    error TEXT, matched_due_at TEXT NOT NULL,
                    started_at TEXT NOT NULL, finished_at TEXT,
                    FOREIGN KEY (rule_id) REFERENCES bot_automations(id) ON DELETE CASCADE
                );
                CREATE TABLE bot_memories (
                    id TEXT PRIMARY KEY, bot_slug TEXT NOT NULL, source TEXT NOT NULL,
                    content TEXT NOT NULL, tags_json TEXT NOT NULL DEFAULT '[]',
                    normalized_key TEXT NOT NULL, created_at TEXT NOT NULL
                );
                CREATE VIRTUAL TABLE bot_memories_fts USING fts5(
                    id UNINDEXED, bot_slug UNINDEXED, content, tags
                );
                CREATE TABLE bot_audit_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, category TEXT NOT NULL,
                    action TEXT NOT NULL, bot_slug TEXT, room_id TEXT,
                    detail_json TEXT NOT NULL DEFAULT '{}', task_id INTEGER,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE bot_leases (
                    lease_key TEXT PRIMARY KEY, owner_pid INTEGER NOT NULL,
                    expires_at INTEGER NOT NULL, lease_epoch INTEGER NOT NULL DEFAULT 1
                );
                CREATE TABLE channels (
                    name TEXT PRIMARY KEY,
                    kind TEXT NOT NULL CHECK (kind IN ('discord', 'slack')),
                    bot_slug TEXT NOT NULL, room_id TEXT, webhook_env TEXT,
                    token_env TEXT, signing_secret_env TEXT, public_key_env TEXT,
                    channel_id TEXT, allowed_channels_json TEXT NOT NULL DEFAULT '[]',
                    allowed_users_json TEXT NOT NULL DEFAULT '[]',
                    require_mention INTEGER NOT NULL DEFAULT 1,
                    created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                );
                CREATE TABLE channel_events (
                    channel_name TEXT NOT NULL, event_id TEXT NOT NULL, created_at TEXT NOT NULL,
                    PRIMARY KEY (channel_name, event_id),
                    FOREIGN KEY (channel_name) REFERENCES channels(name) ON DELETE CASCADE
                );
                CREATE TABLE channel_cursors (
                    channel_name TEXT PRIMARY KEY, cursor TEXT NOT NULL, updated_at TEXT NOT NULL,
                    FOREIGN KEY (channel_name) REFERENCES channels(name) ON DELETE CASCADE
                );
                CREATE TABLE router_health (
                    provider TEXT NOT NULL, model TEXT NOT NULL,
                    consecutive_failures INTEGER NOT NULL DEFAULT 0, cooldown_until TEXT,
                    last_error_code TEXT, last_latency_ms INTEGER,
                    total_requests INTEGER NOT NULL DEFAULT 0, total_fallbacks INTEGER NOT NULL DEFAULT 0,
                    updated_at TEXT NOT NULL, PRIMARY KEY (provider, model)
                );
                CREATE TABLE router_audit (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, created_at TEXT NOT NULL,
                    profile TEXT NOT NULL, selected_provider TEXT NOT NULL,
                    selected_model TEXT NOT NULL, fallback_count INTEGER NOT NULL DEFAULT 0,
                    status TEXT NOT NULL, latency_ms INTEGER NOT NULL DEFAULT 0,
                    thinking_level TEXT
                );
                CREATE TABLE tasks (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, bot_slug TEXT NOT NULL,
                    title TEXT NOT NULL, prompt TEXT NOT NULL, state TEXT NOT NULL,
                    mode TEXT NOT NULL, provider TEXT, model TEXT,
                    requested_thinking TEXT NOT NULL DEFAULT 'auto',
                    effective_thinking TEXT, thinking_note TEXT,
                    stage TEXT NOT NULL DEFAULT 'queued', route_summary TEXT,
                    fallback_count INTEGER NOT NULL DEFAULT 0, latency_ms INTEGER,
                    result_text TEXT, error_text TEXT, confirm_question TEXT,
                    confirm_options_json TEXT NOT NULL DEFAULT '[]',
                    confirm_choice_index INTEGER, confirm_choice_label TEXT,
                    parent_task_id INTEGER, owner_pid INTEGER, options_json TEXT,
                    kg_episode_id TEXT, created_at TEXT NOT NULL, started_at TEXT,
                    updated_at TEXT NOT NULL, finished_at TEXT
                );
                CREATE TABLE task_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                    event_kind TEXT NOT NULL, stage TEXT, message TEXT NOT NULL,
                    payload_json TEXT, created_at TEXT NOT NULL
                );
                CREATE TABLE state_meta (
                    key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL
                );
                INSERT INTO bot_rooms(id, name, created_at) VALUES ('r_v5', 'RealV5Room', '2026-12-01T00:00:00Z');
                INSERT INTO bot_room_members(room_id, slug, joined_at) VALUES ('r_v5', 'alpha', '2026-12-01T00:00:00Z');
                INSERT INTO bot_automations(id, slug, name, schedule_kind, every_ms, prompt, created_at, updated_at)
                VALUES ('sch_v5', 'alpha', 'legacy', 'interval', 60000, 'ping', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
                INSERT INTO tasks(bot_slug, title, prompt, state, mode, created_at, updated_at)
                VALUES ('alpha', 'v5 task', 'hello', 'done', 'auto', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
                INSERT INTO state_meta(key, value, updated_at) VALUES ('pending_wal_scrub', '0', '2026-12-01T00:00:00Z');
                PRAGMA user_version = 5;",
            )
            .unwrap();
        }

        let db = StateDb::open(&db_path).unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, crate::SCHEMA_VERSION);
        let integrity: String = db
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let fk_errs: i64 = {
            let mut stmt = db.conn.prepare("PRAGMA foreign_key_check;").unwrap();
            stmt.query_map([], |_| Ok(())).unwrap().count() as i64
        };
        assert_eq!(fk_errs, 0);
        assert_eq!(db.list_rooms().unwrap().len(), 1);
        assert_eq!(db.list_tasks(None, None, 10).unwrap().len(), 1);
        assert_eq!(db.list_schedule_rules(None).unwrap().len(), 1);

        // H5: verify worktree name reuse after status='removed'
        let ts = now_iso();
        let mk_wt = |id: &str| ManagedWorktree {
            id: id.into(),
            name: "reuse-me".into(),
            repo_root: "/tmp/r".into(),
            worktree_path: format!("/tmp/w/{id}"),
            branch: format!("jeo/{id}"),
            base_branch: "main".into(),
            placement: WorktreePlacement::NewChild,
            parent_worktree_id: None,
            bot_slug: None,
            parent_bot_slug: None,
            status: "active".into(),
            setup_ran: false,
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        db.insert_managed_worktree(&mk_wt("wt1")).unwrap();
        assert!(db.insert_managed_worktree(&mk_wt("wt2")).is_err());
        db.set_managed_worktree_status("wt1", "removed").unwrap();
        db.insert_managed_worktree(&mk_wt("wt2")).unwrap();

        // M1: verify item link upsert
        let item = db
            .create_item("alpha", "PR item", ItemState::Working, "", "", "bot")
            .unwrap();
        let l1 = db
            .add_item_link(item.id, "pr", "org/repo#1", None, "open", "owner")
            .unwrap();
        let l2 = db
            .add_item_link(item.id, "pr", "org/repo#1", None, "merged", "owner")
            .unwrap();
        assert_eq!(l1.id, l2.id);
        assert_eq!(l2.state, "merged");
        assert_eq!(db.count_item_close_blockers(item.id).unwrap().2, 0);

        // L6: verify MAX_ITEM_LINKS enforcement
        for i in 1..jeo_bot_policy::MAX_ITEM_LINKS {
            db.add_item_link(
                item.id,
                "url",
                &format!("https://example.invalid/{i}"),
                None,
                "open",
                "owner",
            )
            .unwrap();
        }
        assert!(db
            .add_item_link(
                item.id,
                "url",
                "https://example.invalid/overflow",
                None,
                "open",
                "owner"
            )
            .is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n11_ensure_v6_enhancements_runs_once_behind_state_meta_marker() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-v6-marker-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        {
            let db = StateDb::open(&db_path).unwrap();
            let marker: String = db
                .conn
                .query_row(
                    "SELECT value FROM state_meta WHERE key = 'wave1_v6_enhancements_v1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(marker, "1");
        }

        // Second open must perform 0 writes and MUST NOT block behind an active write lock.
        let writer = rusqlite::Connection::open(&db_path).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE;").unwrap();
        let db2 = StateDb::open(&db_path).unwrap();
        assert_eq!(db2.conn.total_changes(), 0);
        drop(db2);
        writer.execute_batch("ROLLBACK;").unwrap();
        drop(writer);

        let _ = fs::remove_dir_all(&dir);
    }
}
