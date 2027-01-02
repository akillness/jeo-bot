//! Additive SQLite v12 tables and CRUD operations for the dedicated Agent Layer:
//! `agent_runs`, `agent_steps`, `agent_recovery_actions`, `todo_items`, and `automations_v2`.

use crate::{now_iso, random_hex, StateDb, StoreError};
use jeo_bot_policy::redact_secrets;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub(crate) fn create_v12_schema(conn: &Connection) -> Result<(), StoreError> {
    let has_error_code: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(tasks);")?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "error_code")
    };
    if !has_error_code {
        conn.execute_batch("ALTER TABLE tasks ADD COLUMN error_code TEXT;")?;
    }

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_runs (
            id TEXT PRIMARY KEY,
            session_id TEXT,
            bot_slug TEXT NOT NULL,
            state TEXT NOT NULL,
            intent_json TEXT NOT NULL,
            active_step_idx INTEGER NOT NULL DEFAULT 0,
            active_tool TEXT,
            active_subagent TEXT,
            error_code TEXT,
            error_text TEXT,
            started_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_agent_runs_bot_updated
            ON agent_runs(bot_slug, updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_agent_runs_state
            ON agent_runs(state, updated_at DESC);

        CREATE TABLE IF NOT EXISTS agent_steps (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
            seq INTEGER NOT NULL,
            kind TEXT NOT NULL,
            target TEXT NOT NULL,
            input_redacted_json TEXT NOT NULL,
            output_redacted_json TEXT,
            state TEXT NOT NULL,
            latency_ms INTEGER NOT NULL DEFAULT 0,
            receipt_sha256 TEXT,
            created_at TEXT NOT NULL,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_agent_steps_run_seq
            ON agent_steps(run_id, seq ASC);

        CREATE TABLE IF NOT EXISTS agent_recovery_actions (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
            step_id TEXT,
            action TEXT NOT NULL,
            params_json TEXT NOT NULL,
            actor TEXT NOT NULL,
            outcome TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_agent_recovery_run_created
            ON agent_recovery_actions(run_id, created_at ASC);

        CREATE TABLE IF NOT EXISTS todo_items (
            id TEXT PRIMARY KEY,
            bot_slug TEXT NOT NULL,
            title TEXT NOT NULL,
            body TEXT NOT NULL DEFAULT '',
            state TEXT NOT NULL DEFAULT 'open',
            due_at TEXT,
            source_run_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_todo_items_state_updated
            ON todo_items(state, updated_at DESC);

        CREATE TABLE IF NOT EXISTS automations_v2 (
            id TEXT PRIMARY KEY,
            bot_slug TEXT NOT NULL,
            kind TEXT NOT NULL,
            trigger_spec TEXT NOT NULL,
            precheck_cmd TEXT,
            prompt TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            last_run_at TEXT,
            next_due_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_automations_v2_bot_enabled
            ON automations_v2(bot_slug, enabled);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRunRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub bot_slug: String,
    pub state: String,
    pub intent_json: String,
    pub active_step_idx: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_subagent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_text: Option<String>,
    pub started_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStepRecord {
    pub id: String,
    pub run_id: String,
    pub seq: i64,
    pub kind: String,
    pub target: String,
    pub input_redacted_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_redacted_json: Option<String>,
    pub state: String,
    pub latency_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_sha256: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRecoveryActionRecord {
    pub id: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_id: Option<String>,
    pub action: String,
    pub params_json: String,
    pub actor: String,
    pub outcome: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItemRecord {
    pub id: String,
    pub bot_slug: String,
    pub title: String,
    pub body: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_run_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationV2Record {
    pub id: String,
    pub bot_slug: String,
    pub kind: String,
    pub trigger_spec: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precheck_cmd: Option<String>,
    pub prompt: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_due_at: Option<String>,
}

fn new_id(prefix: &str) -> String {
    let hex = random_hex(8).unwrap_or_else(|_| format!("{}", std::process::id()));
    format!("{prefix}_{hex}")
}

fn map_agent_run(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentRunRecord> {
    Ok(AgentRunRecord {
        id: r.get(0)?,
        session_id: r.get(1)?,
        bot_slug: r.get(2)?,
        state: r.get(3)?,
        intent_json: r.get(4)?,
        active_step_idx: r.get(5)?,
        active_tool: r.get(6)?,
        active_subagent: r.get(7)?,
        error_code: r.get(8)?,
        error_text: r.get(9)?,
        started_at: r.get(10)?,
        updated_at: r.get(11)?,
        finished_at: r.get(12)?,
    })
}

fn map_agent_step(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentStepRecord> {
    Ok(AgentStepRecord {
        id: r.get(0)?,
        run_id: r.get(1)?,
        seq: r.get(2)?,
        kind: r.get(3)?,
        target: r.get(4)?,
        input_redacted_json: r.get(5)?,
        output_redacted_json: r.get(6)?,
        state: r.get(7)?,
        latency_ms: r.get(8)?,
        receipt_sha256: r.get(9)?,
        created_at: r.get(10)?,
        finished_at: r.get(11)?,
    })
}

fn map_recovery_action(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentRecoveryActionRecord> {
    Ok(AgentRecoveryActionRecord {
        id: r.get(0)?,
        run_id: r.get(1)?,
        step_id: r.get(2)?,
        action: r.get(3)?,
        params_json: r.get(4)?,
        actor: r.get(5)?,
        outcome: r.get(6)?,
        created_at: r.get(7)?,
    })
}

fn map_todo(r: &rusqlite::Row<'_>) -> rusqlite::Result<TodoItemRecord> {
    Ok(TodoItemRecord {
        id: r.get(0)?,
        bot_slug: r.get(1)?,
        title: r.get(2)?,
        body: r.get(3)?,
        state: r.get(4)?,
        due_at: r.get(5)?,
        source_run_id: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn map_automation_v2(r: &rusqlite::Row<'_>) -> rusqlite::Result<AutomationV2Record> {
    let enabled_i: i64 = r.get(6)?;
    Ok(AutomationV2Record {
        id: r.get(0)?,
        bot_slug: r.get(1)?,
        kind: r.get(2)?,
        trigger_spec: r.get(3)?,
        precheck_cmd: r.get(4)?,
        prompt: r.get(5)?,
        enabled: enabled_i != 0,
        last_run_at: r.get(7)?,
        next_due_at: r.get(8)?,
    })
}

#[derive(Debug, Default, Clone)]
pub struct AgentRunUpdate<'a> {
    pub state: Option<&'a str>,
    pub intent_json: Option<&'a str>,
    pub active_step_idx: Option<i64>,
    pub active_tool: Option<Option<&'a str>>,
    pub active_subagent: Option<Option<&'a str>>,
    pub error_code: Option<Option<&'a str>>,
    pub error_text: Option<Option<&'a str>>,
    pub finished: bool,
}

impl StateDb {
    pub fn create_agent_run(
        &self,
        session_id: Option<&str>,
        bot_slug: &str,
        state: &str,
        intent_json: &str,
    ) -> Result<AgentRunRecord, StoreError> {
        let id = new_id("arun");
        let ts = now_iso();
        let safe_intent = redact_secrets(intent_json).text;
        self.conn.execute(
            "INSERT INTO agent_runs (
                id, session_id, bot_slug, state, intent_json, active_step_idx,
                started_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?6)",
            params![id, session_id, bot_slug, state, safe_intent, ts],
        )?;
        self.get_agent_run(&id)?
            .ok_or_else(|| StoreError::InvalidArg("failed to load created agent_run".into()))
    }

    pub fn update_agent_run(
        &self,
        id: &str,
        upd: AgentRunUpdate<'_>,
    ) -> Result<AgentRunRecord, StoreError> {
        let Some(current) = self.get_agent_run(id)? else {
            return Err(StoreError::InvalidArg(format!(
                "agent_run '{id}' not found"
            )));
        };
        let ts = now_iso();
        let state = upd.state.unwrap_or(&current.state);
        let intent_json = upd
            .intent_json
            .map(|s| redact_secrets(s).text)
            .unwrap_or(current.intent_json);
        let active_step_idx = upd.active_step_idx.unwrap_or(current.active_step_idx);
        let active_tool = match upd.active_tool {
            Some(v) => v.map(str::to_string),
            None => current.active_tool,
        };
        let active_subagent = match upd.active_subagent {
            Some(v) => v.map(str::to_string),
            None => current.active_subagent,
        };
        let error_code = match upd.error_code {
            Some(v) => v.map(str::to_string),
            None => current.error_code,
        };
        let error_text = match upd.error_text {
            Some(v) => v.map(|s| redact_secrets(s).text),
            None => current.error_text,
        };
        let finished_at = if upd.finished {
            Some(ts.clone())
        } else if matches!(state, "running" | "queued" | "paused" | "blocked") {
            None
        } else {
            current.finished_at
        };
        self.conn.execute(
            "UPDATE agent_runs
             SET state = ?1, intent_json = ?2, active_step_idx = ?3,
                 active_tool = ?4, active_subagent = ?5,
                 error_code = ?6, error_text = ?7,
                 updated_at = ?8, finished_at = ?9
             WHERE id = ?10",
            params![
                state,
                intent_json,
                active_step_idx,
                active_tool,
                active_subagent,
                error_code,
                error_text,
                ts,
                finished_at,
                id
            ],
        )?;
        self.get_agent_run(id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("agent_run '{id}' disappeared")))
    }

    pub fn get_agent_run(&self, id: &str) -> Result<Option<AgentRunRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, session_id, bot_slug, state, intent_json, active_step_idx,
                        active_tool, active_subagent, error_code, error_text,
                        started_at, updated_at, finished_at
                 FROM agent_runs WHERE id = ?1",
                params![id],
                map_agent_run,
            )
            .optional()?)
    }

    pub fn list_agent_runs(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentRunRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, session_id, bot_slug, state, intent_json, active_step_idx,
                        active_tool, active_subagent, error_code, error_text,
                        started_at, updated_at, finished_at
                 FROM agent_runs WHERE bot_slug = ?1
                 ORDER BY updated_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, cap], map_agent_run)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, session_id, bot_slug, state, intent_json, active_step_idx,
                        active_tool, active_subagent, error_code, error_text,
                        started_at, updated_at, finished_at
                 FROM agent_runs
                 ORDER BY updated_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], map_agent_run)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_agent_step(
        &self,
        run_id: &str,
        seq: i64,
        kind: &str,
        target: &str,
        input_json: &str,
        output_json: Option<&str>,
        state: &str,
        latency_ms: i64,
        receipt_sha256: Option<&str>,
    ) -> Result<AgentStepRecord, StoreError> {
        let id = new_id("astep");
        let ts = now_iso();
        let finished_at =
            matches!(state, "completed" | "failed" | "skipped" | "cancelled").then(|| ts.clone());
        let safe_in = redact_secrets(input_json).text;
        let safe_out = output_json.map(|s| redact_secrets(s).text);
        self.conn.execute(
            "INSERT INTO agent_steps (
                id, run_id, seq, kind, target, input_redacted_json, output_redacted_json,
                state, latency_ms, receipt_sha256, created_at, finished_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                run_id,
                seq,
                kind,
                target,
                safe_in,
                safe_out,
                state,
                latency_ms.max(0),
                receipt_sha256,
                ts,
                finished_at
            ],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, run_id, seq, kind, target, input_redacted_json, output_redacted_json,
                    state, latency_ms, receipt_sha256, created_at, finished_at
             FROM agent_steps WHERE id = ?1",
            params![id],
            map_agent_step,
        )?)
    }

    pub fn update_agent_step(
        &self,
        id: &str,
        state: &str,
        output_json: Option<&str>,
        latency_ms: i64,
        receipt_sha256: Option<&str>,
    ) -> Result<AgentStepRecord, StoreError> {
        let ts = now_iso();
        let finished_at =
            matches!(state, "completed" | "failed" | "skipped" | "cancelled").then(|| ts.clone());
        let safe_out = output_json.map(|s| redact_secrets(s).text);
        self.conn.execute(
            "UPDATE agent_steps
             SET state = ?1,
                 output_redacted_json = COALESCE(?2, output_redacted_json),
                 latency_ms = ?3,
                 receipt_sha256 = COALESCE(?4, receipt_sha256),
                 finished_at = COALESCE(?5, finished_at)
             WHERE id = ?6",
            params![
                state,
                safe_out,
                latency_ms.max(0),
                receipt_sha256,
                finished_at,
                id
            ],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, run_id, seq, kind, target, input_redacted_json, output_redacted_json,
                    state, latency_ms, receipt_sha256, created_at, finished_at
             FROM agent_steps WHERE id = ?1",
            params![id],
            map_agent_step,
        )?)
    }

    pub fn list_agent_steps(&self, run_id: &str) -> Result<Vec<AgentStepRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, seq, kind, target, input_redacted_json, output_redacted_json,
                    state, latency_ms, receipt_sha256, created_at, finished_at
             FROM agent_steps WHERE run_id = ?1 ORDER BY seq ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], map_agent_step)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn record_agent_recovery_action(
        &self,
        run_id: &str,
        step_id: Option<&str>,
        action: &str,
        params_json: &str,
        actor: &str,
        outcome: &str,
    ) -> Result<AgentRecoveryActionRecord, StoreError> {
        let id = new_id("arec");
        let ts = now_iso();
        let safe_params = redact_secrets(params_json).text;
        let safe_outcome = redact_secrets(outcome).text;
        self.conn.execute(
            "INSERT INTO agent_recovery_actions (
                id, run_id, step_id, action, params_json, actor, outcome, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                run_id,
                step_id,
                action,
                safe_params,
                actor,
                safe_outcome,
                ts
            ],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, run_id, step_id, action, params_json, actor, outcome, created_at
             FROM agent_recovery_actions WHERE id = ?1",
            params![id],
            map_recovery_action,
        )?)
    }

    pub fn list_agent_recovery_actions(
        &self,
        run_id: &str,
    ) -> Result<Vec<AgentRecoveryActionRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, step_id, action, params_json, actor, outcome, created_at
             FROM agent_recovery_actions WHERE run_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], map_recovery_action)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn create_todo_item(
        &self,
        bot_slug: &str,
        title: &str,
        body: &str,
        due_at: Option<&str>,
        source_run_id: Option<&str>,
    ) -> Result<TodoItemRecord, StoreError> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err(StoreError::InvalidArg("todo title cannot be empty".into()));
        }
        let id = new_id("todo");
        let ts = now_iso();
        let safe_title = redact_secrets(clean_title).text;
        let safe_body = redact_secrets(body.trim()).text;
        self.conn.execute(
            "INSERT INTO todo_items (
                id, bot_slug, title, body, state, due_at, source_run_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?7, ?7)",
            params![
                id,
                bot_slug,
                safe_title,
                safe_body,
                due_at,
                source_run_id,
                ts
            ],
        )?;
        self.get_todo_item(&id)?
            .ok_or_else(|| StoreError::InvalidArg("failed to load created todo".into()))
    }

    pub fn get_todo_item(&self, id: &str) -> Result<Option<TodoItemRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, title, body, state, due_at, source_run_id, created_at, updated_at
                 FROM todo_items WHERE id = ?1",
                params![id],
                map_todo,
            )
            .optional()?)
    }

    pub fn list_todo_items(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<TodoItemRecord>, StoreError> {
        let cap = limit.clamp(1, 500) as i64;
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, title, body, state, due_at, source_run_id, created_at, updated_at
                 FROM todo_items WHERE bot_slug = ?1
                 ORDER BY CASE state WHEN 'open' THEN 0 ELSE 1 END, updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, cap], map_todo)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, title, body, state, due_at, source_run_id, created_at, updated_at
                 FROM todo_items
                 ORDER BY CASE state WHEN 'open' THEN 0 ELSE 1 END, updated_at DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], map_todo)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn toggle_todo_item(&self, id: &str) -> Result<TodoItemRecord, StoreError> {
        let Some(current) = self.get_todo_item(id)? else {
            return Err(StoreError::InvalidArg(format!("todo '{id}' not found")));
        };
        let next_state = if current.state == "done" {
            "open"
        } else {
            "done"
        };
        let ts = now_iso();
        self.conn.execute(
            "UPDATE todo_items SET state = ?1, updated_at = ?2 WHERE id = ?3",
            params![next_state, ts, id],
        )?;
        self.get_todo_item(id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("todo '{id}' disappeared")))
    }

    pub fn delete_todo_item(&self, id: &str) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM todo_items WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }

    pub fn create_automation_v2(
        &self,
        bot_slug: &str,
        kind: &str,
        trigger_spec: &str,
        precheck_cmd: Option<&str>,
        prompt: &str,
        next_due_at: Option<&str>,
    ) -> Result<AutomationV2Record, StoreError> {
        let id = new_id("auto2");
        let safe_prompt = redact_secrets(prompt.trim()).text;
        let safe_precheck = precheck_cmd.map(|s| redact_secrets(s.trim()).text);
        self.conn.execute(
            "INSERT INTO automations_v2 (
                id, bot_slug, kind, trigger_spec, precheck_cmd, prompt, enabled, last_run_at, next_due_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, NULL, ?7)",
            params![id, bot_slug, kind, trigger_spec, safe_precheck, safe_prompt, next_due_at],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, bot_slug, kind, trigger_spec, precheck_cmd, prompt, enabled, last_run_at, next_due_at
             FROM automations_v2 WHERE id = ?1",
            params![id],
            map_automation_v2,
        )?)
    }

    pub fn list_automations_v2(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AutomationV2Record>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, kind, trigger_spec, precheck_cmd, prompt, enabled, last_run_at, next_due_at
                 FROM automations_v2 WHERE bot_slug = ?1 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, cap], map_automation_v2)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, kind, trigger_spec, precheck_cmd, prompt, enabled, last_run_at, next_due_at
                 FROM automations_v2 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], map_automation_v2)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }
}
