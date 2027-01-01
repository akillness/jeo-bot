//! Additive SQLite v15 tables and CRUD operations for Phase S4-A:
//! - `subagent_runs`: Bot -> Sub-Agent execution tree with capability token hash,
//!   `lease_epoch` fencing, CAS state transitions, and bounded step budgets.
//! - `subagent_ephemeral_traces`: Tier 1 isolated ephemeral trace rows (secret/PII redacted,
//!   TTL-expiring, purged via `purge_expired_subagent_traces`, scrubbed on atomic forget).

use crate::{
    contains_normalized_key_on_token_boundary, normalize_memory_fact, now_iso, random_hex, StateDb,
    StoreError,
};
use chrono::{Duration, Utc};
use jeo_bot_policy::{
    can_subagent_transition, clamp_subagent_step_budget, is_terminal_subagent_state,
    redact_secrets, redact_secrets_and_pii, scrub_skill_doc_secrets, validate_bot_slug,
    SubagentRole, SubagentRunState, DEFAULT_EPHEMERAL_TRACE_TTL_DAYS,
    MAX_CONCURRENT_SUBAGENTS_PER_BOT,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

pub(crate) fn create_v15_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS subagent_runs (
            id TEXT PRIMARY KEY,
            parent_run_id TEXT NOT NULL,
            owner_bot_slug TEXT NOT NULL,
            role TEXT NOT NULL,
            execution_target TEXT NOT NULL,
            capability_token_sha256 TEXT NOT NULL,
            lease_epoch INTEGER NOT NULL DEFAULT 1,
            state TEXT NOT NULL,
            step_budget INTEGER NOT NULL DEFAULT 16,
            steps_used INTEGER NOT NULL DEFAULT 0,
            summary_text TEXT,
            error_kind TEXT,
            created_at TEXT NOT NULL,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_subagent_runs_parent
            ON subagent_runs(parent_run_id, state);
        CREATE INDEX IF NOT EXISTS idx_subagent_runs_owner
            ON subagent_runs(owner_bot_slug, created_at DESC);

        CREATE TABLE IF NOT EXISTS subagent_ephemeral_traces (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            subagent_run_id TEXT NOT NULL,
            step_index INTEGER NOT NULL,
            event_kind TEXT NOT NULL,
            payload_redacted TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_subagent_traces_run
            ON subagent_ephemeral_traces(subagent_run_id, step_index);
        CREATE INDEX IF NOT EXISTS idx_subagent_traces_exp
            ON subagent_ephemeral_traces(expires_at);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentRunRecord {
    pub id: String,
    pub parent_run_id: String,
    pub owner_bot_slug: String,
    pub role: String,
    pub execution_target: String,
    pub capability_token_sha256: String,
    pub lease_epoch: u64,
    pub state: String,
    pub step_budget: u32,
    pub steps_used: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSubagentRun {
    pub id: Option<String>,
    pub parent_run_id: String,
    pub owner_bot_slug: String,
    pub role: SubagentRole,
    pub execution_target: String,
    pub capability_token_sha256: String,
    pub lease_epoch: u64,
    pub step_budget: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentTraceRecord {
    pub id: i64,
    pub subagent_run_id: String,
    pub step_index: i64,
    pub event_kind: String,
    pub payload_redacted: String,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentForgetReport {
    pub traces_deleted: usize,
    pub summaries_scrubbed: usize,
}

fn validate_sha256_hex(raw: &str) -> Result<String, StoreError> {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(StoreError::InvalidArg(
            "capability_token_sha256 must be 64 lowercase hex characters".to_string(),
        ));
    }
    Ok(clean)
}

fn redact_trace_payload(raw: &str) -> String {
    let step1 = scrub_skill_doc_secrets(raw);
    redact_secrets_and_pii(&step1).text
}

fn redact_summary(raw: &str) -> String {
    let step1 = scrub_skill_doc_secrets(raw);
    redact_secrets(&step1).text
}

fn map_subagent_run(r: &rusqlite::Row<'_>) -> rusqlite::Result<SubagentRunRecord> {
    Ok(SubagentRunRecord {
        id: r.get(0)?,
        parent_run_id: r.get(1)?,
        owner_bot_slug: r.get(2)?,
        role: r.get(3)?,
        execution_target: r.get(4)?,
        capability_token_sha256: r.get(5)?,
        lease_epoch: r.get::<_, i64>(6)?.max(0) as u64,
        state: r.get(7)?,
        step_budget: r.get::<_, i64>(8)?.max(0) as u32,
        steps_used: r.get::<_, i64>(9)?.max(0) as u32,
        summary_text: r.get(10)?,
        error_kind: r.get(11)?,
        created_at: r.get(12)?,
        finished_at: r.get(13)?,
    })
}

fn map_subagent_trace(r: &rusqlite::Row<'_>) -> rusqlite::Result<SubagentTraceRecord> {
    Ok(SubagentTraceRecord {
        id: r.get(0)?,
        subagent_run_id: r.get(1)?,
        step_index: r.get(2)?,
        event_kind: r.get(3)?,
        payload_redacted: r.get(4)?,
        expires_at: r.get(5)?,
        created_at: r.get(6)?,
    })
}

impl StateDb {
    pub fn count_active_subagent_runs(&self, owner_bot_slug: &str) -> Result<u32, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM subagent_runs
             WHERE owner_bot_slug = ?1 AND state IN ('queued', 'running', 'waiting_confirm')",
            params![owner_bot_slug],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    pub fn create_subagent_run(
        &self,
        input: &NewSubagentRun,
    ) -> Result<SubagentRunRecord, StoreError> {
        validate_bot_slug(&input.owner_bot_slug)?;
        let parent_id = input.parent_run_id.trim();
        let target = input.execution_target.trim();
        if parent_id.is_empty() || target.is_empty() {
            return Err(StoreError::InvalidArg(
                "parent_run_id and execution_target are required".to_string(),
            ));
        }
        if input.lease_epoch == 0 {
            return Err(StoreError::InvalidArg(
                "lease_epoch must be >= 1".to_string(),
            ));
        }
        let token_hash = validate_sha256_hex(&input.capability_token_sha256)?;
        let budget = clamp_subagent_step_budget(input.step_budget);
        let id = match input.id.as_deref() {
            Some(raw) if !raw.trim().is_empty() => raw.trim().to_string(),
            _ => format!("sub_{}", random_hex(8)?),
        };
        let ts = now_iso();

        self.with_savepoint("sp_subagent_create", |conn| {
            let active: i64 = conn.query_row(
                "SELECT COUNT(*) FROM subagent_runs
                 WHERE owner_bot_slug = ?1 AND state IN ('queued', 'running', 'waiting_confirm')",
                params![input.owner_bot_slug],
                |r| r.get(0),
            )?;
            if active as u32 >= MAX_CONCURRENT_SUBAGENTS_PER_BOT {
                return Err(StoreError::Conflict(format!(
                    "bot '{}' reached MAX_CONCURRENT_SUBAGENTS_PER_BOT ({MAX_CONCURRENT_SUBAGENTS_PER_BOT})",
                    input.owner_bot_slug
                )));
            }
            conn.execute(
                "INSERT INTO subagent_runs(
                    id, parent_run_id, owner_bot_slug, role, execution_target,
                    capability_token_sha256, lease_epoch, state, step_budget, steps_used,
                    summary_text, error_kind, created_at, finished_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, 0, NULL, NULL, ?9, NULL)",
                params![
                    id,
                    parent_id,
                    input.owner_bot_slug,
                    input.role.as_str(),
                    target,
                    token_hash,
                    input.lease_epoch as i64,
                    budget as i64,
                    ts
                ],
            )?;
            Ok(())
        })?;
        self.get_subagent_run(&id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("subagent run '{id}' missing")))
    }

    pub fn get_subagent_run(&self, id: &str) -> Result<Option<SubagentRunRecord>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, parent_run_id, owner_bot_slug, role, execution_target,
                        capability_token_sha256, lease_epoch, state, step_budget, steps_used,
                        summary_text, error_kind, created_at, finished_at
                 FROM subagent_runs WHERE id = ?1",
                params![id],
                map_subagent_run,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_subagent_runs_for_bot(
        &self,
        owner_bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<SubagentRunRecord>, StoreError> {
        validate_bot_slug(owner_bot_slug)?;
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_run_id, owner_bot_slug, role, execution_target,
                    capability_token_sha256, lease_epoch, state, step_budget, steps_used,
                    summary_text, error_kind, created_at, finished_at
             FROM subagent_runs
             WHERE owner_bot_slug = ?1
             ORDER BY created_at DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![owner_bot_slug, cap], map_subagent_run)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_subagent_runs_for_parent(
        &self,
        parent_run_id: &str,
    ) -> Result<Vec<SubagentRunRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_run_id, owner_bot_slug, role, execution_target,
                    capability_token_sha256, lease_epoch, state, step_budget, steps_used,
                    summary_text, error_kind, created_at, finished_at
             FROM subagent_runs
             WHERE parent_run_id = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt
            .query_map(params![parent_run_id], map_subagent_run)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// CAS state transition fenced on both `expected_state` and `lease_epoch`.
    #[allow(clippy::too_many_arguments)]
    pub fn transition_subagent_run_cas(
        &self,
        id: &str,
        expected_state: SubagentRunState,
        next_state: SubagentRunState,
        lease_epoch: u64,
        steps_used: Option<u32>,
        summary_text: Option<&str>,
        error_kind: Option<&str>,
    ) -> Result<SubagentRunRecord, StoreError> {
        if !can_subagent_transition(expected_state, next_state) {
            return Err(StoreError::Conflict(format!(
                "invalid subagent transition '{}' -> '{}'",
                expected_state.as_str(),
                next_state.as_str()
            )));
        }
        let redacted_summary = summary_text.map(redact_summary);
        let safe_err = error_kind.map(redact_summary);
        let finished_at = is_terminal_subagent_state(next_state).then(now_iso);

        self.with_savepoint("sp_subagent_cas", |conn| {
            let current: Option<(String, i64, i64, i64)> = conn
                .query_row(
                    "SELECT state, lease_epoch, step_budget, steps_used
                     FROM subagent_runs WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((cur_state_s, cur_epoch, step_budget, cur_steps)) = current else {
                return Err(StoreError::InvalidArg(format!(
                    "subagent run '{id}' not found"
                )));
            };
            if cur_epoch.max(0) as u64 != lease_epoch {
                return Err(StoreError::Conflict(format!(
                    "subagent run '{id}' lease_epoch mismatch (expected {cur_epoch}, got {lease_epoch})"
                )));
            }
            let cur_state = SubagentRunState::from_str(&cur_state_s)
                .map_err(StoreError::InvalidArg)?;
            if cur_state != expected_state {
                return Err(StoreError::Conflict(format!(
                    "subagent run '{id}' state mismatch (expected '{}', actual '{}')",
                    expected_state.as_str(),
                    cur_state.as_str()
                )));
            }
            let clamped_steps = steps_used
                .map(|s| s.min(step_budget.max(0) as u32) as i64)
                .unwrap_or(cur_steps);
            let updated = conn.execute(
                "UPDATE subagent_runs
                 SET state = ?1,
                     steps_used = ?2,
                     summary_text = COALESCE(?3, summary_text),
                     error_kind = COALESCE(?4, error_kind),
                     finished_at = COALESCE(?5, finished_at)
                 WHERE id = ?6 AND state = ?7 AND lease_epoch = ?8",
                params![
                    next_state.as_str(),
                    clamped_steps,
                    redacted_summary,
                    safe_err,
                    finished_at,
                    id,
                    expected_state.as_str(),
                    lease_epoch as i64
                ],
            )?;
            if updated != 1 {
                return Err(StoreError::Conflict(format!(
                    "subagent run '{id}' CAS update lost race"
                )));
            }
            Ok(())
        })?;
        self.get_subagent_run(id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("subagent run '{id}' missing")))
    }

    pub fn append_subagent_trace(
        &self,
        subagent_run_id: &str,
        lease_epoch: u64,
        step_index: i64,
        event_kind: &str,
        raw_payload: &str,
    ) -> Result<SubagentTraceRecord, StoreError> {
        let expires_at = (Utc::now() + Duration::days(i64::from(DEFAULT_EPHEMERAL_TRACE_TTL_DAYS)))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.append_subagent_trace_with_expiry(
            subagent_run_id,
            lease_epoch,
            step_index,
            event_kind,
            raw_payload,
            &expires_at,
        )
    }

    pub fn append_subagent_trace_with_expiry(
        &self,
        subagent_run_id: &str,
        lease_epoch: u64,
        step_index: i64,
        event_kind: &str,
        raw_payload: &str,
        expires_at: &str,
    ) -> Result<SubagentTraceRecord, StoreError> {
        let kind = event_kind.trim();
        if kind.is_empty() {
            return Err(StoreError::InvalidArg(
                "trace event_kind cannot be empty".to_string(),
            ));
        }
        let redacted = redact_trace_payload(raw_payload);
        let ts = now_iso();
        let row_id = self.with_savepoint("sp_subagent_trace", |conn| {
            let cur_epoch: Option<i64> = conn
                .query_row(
                    "SELECT lease_epoch FROM subagent_runs WHERE id = ?1",
                    params![subagent_run_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(ep) = cur_epoch else {
                return Err(StoreError::InvalidArg(format!(
                    "subagent run '{subagent_run_id}' not found"
                )));
            };
            if ep.max(0) as u64 != lease_epoch {
                return Err(StoreError::Conflict(format!(
                    "subagent trace lease_epoch mismatch for '{subagent_run_id}'"
                )));
            }
            conn.execute(
                "INSERT INTO subagent_ephemeral_traces(
                    subagent_run_id, step_index, event_kind, payload_redacted, expires_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![subagent_run_id, step_index, kind, redacted, expires_at, ts],
            )?;
            Ok(conn.last_insert_rowid())
        })?;
        Ok(SubagentTraceRecord {
            id: row_id,
            subagent_run_id: subagent_run_id.to_string(),
            step_index,
            event_kind: kind.to_string(),
            payload_redacted: redacted,
            expires_at: expires_at.to_string(),
            created_at: ts,
        })
    }

    pub fn list_subagent_traces(
        &self,
        subagent_run_id: &str,
        limit: usize,
    ) -> Result<Vec<SubagentTraceRecord>, StoreError> {
        let cap = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, subagent_run_id, step_index, event_kind, payload_redacted, expires_at, created_at
             FROM subagent_ephemeral_traces
             WHERE subagent_run_id = ?1
             ORDER BY step_index ASC, id ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![subagent_run_id, cap], map_subagent_trace)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn purge_expired_subagent_traces(
        &self,
        cutoff_iso: Option<&str>,
    ) -> Result<usize, StoreError> {
        let now_s = now_iso();
        let cutoff = cutoff_iso.unwrap_or(&now_s);
        let deleted = self.conn.execute(
            "DELETE FROM subagent_ephemeral_traces WHERE expires_at <= ?1",
            params![cutoff],
        )?;
        Ok(deleted)
    }

    /// Fail-closed forget helper: deletes matching Tier 1 ephemeral traces and scrubs
    /// matching `summary_text` on `subagent_runs` owned by `owner_bot_slug`.
    pub fn forget_subagent_traces_for_bot(
        &self,
        owner_bot_slug: &str,
        norm_key: &str,
    ) -> Result<SubagentForgetReport, StoreError> {
        let norm = normalize_memory_fact(norm_key);
        if norm.is_empty() {
            return Ok(SubagentForgetReport::default());
        }
        let mut report = SubagentForgetReport::default();
        self.with_savepoint("sp_subagent_forget", |conn| {
            let trace_matches: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT t.id, t.payload_redacted
                     FROM subagent_ephemeral_traces t
                     JOIN subagent_runs r ON r.id = t.subagent_run_id
                     WHERE r.owner_bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![owner_bot_slug], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut ids = Vec::new();
                for row in rows {
                    let (tid, payload) = row?;
                    if contains_normalized_key_on_token_boundary(&payload, &norm) {
                        ids.push(tid);
                    }
                }
                ids
            };
            for tid in trace_matches {
                report.traces_deleted += conn.execute(
                    "DELETE FROM subagent_ephemeral_traces WHERE id = ?1",
                    params![tid],
                )?;
            }

            let summary_matches: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, summary_text FROM subagent_runs
                     WHERE owner_bot_slug = ?1 AND summary_text IS NOT NULL",
                )?;
                let rows = stmt.query_map(params![owner_bot_slug], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut ids = Vec::new();
                for row in rows {
                    let (rid, summary) = row?;
                    if contains_normalized_key_on_token_boundary(&summary, &norm) {
                        ids.push(rid);
                    }
                }
                ids
            };
            for rid in summary_matches {
                report.summaries_scrubbed += conn.execute(
                    "UPDATE subagent_runs SET summary_text = NULL WHERE id = ?1",
                    params![rid],
                )?;
            }
            Ok(())
        })?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;
    use jeo_bot_policy::sha256_hex;

    fn sample_hash(tag: &str) -> String {
        sha256_hex(tag.as_bytes())
    }

    #[test]
    fn lossless_v14_to_v15_migration_preserves_existing_rows() {
        let dir2 =
            std::env::temp_dir().join(format!("jeobts-v14-v15-full-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir2).unwrap();
        let db_path2 = dir2.join("state.db");
        {
            let db = StateDb::open(&db_path2).unwrap();
            db.conn
                .execute(
                    "INSERT INTO agent_runs(id, bot_slug, state, intent_json, started_at, updated_at)
                     VALUES ('run_v14', 'alpha', 'completed', '{\"cap\":\"direct_reply\"}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    [],
                )
                .unwrap();
            db.conn
                .execute(
                    "INSERT INTO plugins_v2(
                        id, slug, name, version, source_kind, source_ref, content_sha256, installed_at, updated_at
                     ) VALUES (
                        'plg_v14', 'keep-plg', 'Keep', '1.0.0', 'manifest', 'inline',
                        'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                     )",
                    [],
                )
                .unwrap();
            db.conn
                .execute_batch(
                    "DROP TABLE IF EXISTS subagent_ephemeral_traces;
                     DROP TABLE IF EXISTS subagent_runs;
                     PRAGMA user_version = 14;",
                )
                .unwrap();
        }

        let reopened = StateDb::open(&db_path2).unwrap();
        let ver: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        assert_eq!(SCHEMA_VERSION, 17);
        let run_exists: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM agent_runs WHERE id = 'run_v14'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(run_exists, 1);
        let plg_exists: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM plugins_v2 WHERE slug = 'keep-plg'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(plg_exists, 1);
        assert!(reopened
            .list_subagent_runs_for_bot("alpha", 10)
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn subagent_cas_fencing_concurrency_scrub_ttl_and_forget() {
        let db = StateDb::open_in_memory().unwrap();
        let run = db
            .create_subagent_run(&NewSubagentRun {
                id: Some("sub_one".into()),
                parent_run_id: "run_parent".into(),
                owner_bot_slug: "coder".into(),
                role: SubagentRole::Researcher,
                execution_target: "local_worktree".into(),
                capability_token_sha256: sample_hash("tok1"),
                lease_epoch: 2,
                step_budget: 99, // clamped to 32
            })
            .unwrap();
        assert_eq!(run.step_budget, 32);
        assert_eq!(run.state, "queued");

        // Wrong epoch rejected on CAS and trace append.
        assert!(db
            .transition_subagent_run_cas(
                "sub_one",
                SubagentRunState::Queued,
                SubagentRunState::Running,
                99,
                None,
                None,
                None
            )
            .is_err());
        assert!(db
            .append_subagent_trace("sub_one", 99, 1, "thought", "nope")
            .is_err());

        // Valid transitions & secret scrubbing in trace and summary.
        let running = db
            .transition_subagent_run_cas(
                "sub_one",
                SubagentRunState::Queued,
                SubagentRunState::Running,
                2,
                Some(1),
                None,
                None,
            )
            .unwrap();
        assert_eq!(running.state, "running");

        let trace = db
            .append_subagent_trace_with_expiry(
                "sub_one",
                2,
                1,
                "tool_result",
                "found api_key: sk-ant-api03-supersecretsecretsecret999\nnote canary-alpha-77",
                "2020-01-01T00:00:00.000Z",
            )
            .unwrap();
        assert!(!trace.payload_redacted.contains("sk-ant-api03-supersecret"));
        assert!(trace.payload_redacted.contains("canary-alpha-77"));

        let done = db
            .transition_subagent_run_cas(
                "sub_one",
                SubagentRunState::Running,
                SubagentRunState::Done,
                2,
                Some(3),
                Some("summary canary-alpha-77\napi_key: sk-ant-api03-supersecretsecretsecret999"),
                None,
            )
            .unwrap();
        assert!(done.finished_at.is_some());
        assert!(!done
            .summary_text
            .as_deref()
            .unwrap()
            .contains("sk-ant-api03-supersecret"));

        // Forget scrubs matching trace + summary before TTL purge.
        let fg = db
            .forget_subagent_traces_for_bot("coder", "canary-alpha-77")
            .unwrap();
        assert_eq!(fg.traces_deleted, 1);
        assert_eq!(fg.summaries_scrubbed, 1);
        assert!(db
            .get_subagent_run("sub_one")
            .unwrap()
            .unwrap()
            .summary_text
            .is_none());

        // Concurrency cap enforced at 4 active runs per bot.
        for i in 0..4 {
            db.create_subagent_run(&NewSubagentRun {
                id: Some(format!("sub_c{i}")),
                parent_run_id: "run_parent".into(),
                owner_bot_slug: "coder".into(),
                role: SubagentRole::Coder,
                execution_target: "local_worktree".into(),
                capability_token_sha256: sample_hash(&format!("tokc{i}")),
                lease_epoch: 1,
                step_budget: 0,
            })
            .unwrap();
        }
        assert!(db
            .create_subagent_run(&NewSubagentRun {
                id: Some("sub_overflow".into()),
                parent_run_id: "run_parent".into(),
                owner_bot_slug: "coder".into(),
                role: SubagentRole::Verifier,
                execution_target: "local_worktree".into(),
                capability_token_sha256: sample_hash("overflow"),
                lease_epoch: 1,
                step_budget: 0,
            })
            .is_err());

        // TTL purge removes expired traces only.
        db.append_subagent_trace_with_expiry(
            "sub_c0",
            1,
            0,
            "thought",
            "old trace",
            "2020-01-01T00:00:00.000Z",
        )
        .unwrap();
        db.append_subagent_trace_with_expiry(
            "sub_c0",
            1,
            1,
            "thought",
            "fresh trace",
            "2099-01-01T00:00:00.000Z",
        )
        .unwrap();
        assert_eq!(
            db.purge_expired_subagent_traces(Some("2027-01-01T00:00:00.000Z"))
                .unwrap(),
            1
        );
        let remaining = db.list_subagent_traces("sub_c0", 10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].payload_redacted, "fresh trace");
    }
}
