//! L2 JEV cache (2,000-entry cap), shadow log (5,000-row ring), tool output recall
//! (200-row / 4 MiB cap), episodic turns (trigger-only FTS5), and fenced `kg_leases`.

use crate::{fts_escape_query, KgDb, KgError};
use jeo_bot_policy::{redact_secrets_and_pii, sha256_hex};
use jeo_bot_store::{is_pid_alive, now_iso, now_ms};
use jeo_bot_types::JevPriorityLane;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;

pub const JEV_L2_CACHE_MAX_ENTRIES: i64 = 2000;
pub const JEV_SHADOW_LOG_MAX_ROWS: i64 = 5000;
pub const TOOL_RECALL_MAX_ROWS: i64 = 200;
pub const TOOL_RECALL_MAX_ROW_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevShadowReport {
    pub total_rows: u64,
    pub agreements: u64,
    pub agreement_rate: f64,
    pub avg_baseline_latency_ms: f64,
    pub avg_jev_latency_ms: f64,
    pub avg_confidence: f64,
    pub by_op: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodicTurn {
    pub id: i64,
    pub bot_slug: String,
    pub session_id: String,
    pub role: String,
    pub content_hash: String,
    pub content_redacted: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRecallEntry {
    pub hash: String,
    pub cmd: String,
    pub exit_code: Option<i32>,
    pub raw_blob: Vec<u8>,
    pub created_at: String,
}

fn kg_in_proc_leases() -> &'static Mutex<BTreeMap<(PathBuf, String), ThreadId>> {
    static MAP: OnceLock<Mutex<BTreeMap<(PathBuf, String), ThreadId>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(BTreeMap::new()))
}

impl KgDb {
    /// Store an L2 JEV cache entry (2,000-entry cap).
    /// NEVER caches `P0` enforce decisions, errors, or payloads with redacted secrets.
    #[allow(clippy::too_many_arguments)]
    pub fn put_jev_cache(
        &self,
        cache_key: &str,
        op: &str,
        lane: JevPriorityLane,
        enforce_mode: bool,
        backend_kind: &str,
        model: &str,
        response_json: &str,
        ttl_secs: i64,
    ) -> Result<bool, KgError> {
        if (lane == JevPriorityLane::P0 && enforce_mode) || ttl_secs <= 0 {
            return Ok(false);
        }
        let lower = response_json.to_ascii_lowercase();
        if lower.contains("\"error\"") && !lower.contains("\"error\":null") {
            return Ok(false);
        }
        let report = redact_secrets_and_pii(response_json);
        if report.redacted_lines > 0 || report.dropped_key_blocks > 0 || report.redacted_pii > 0 {
            return Ok(false);
        }
        let expires_at = now_ms().saturating_add(ttl_secs.saturating_mul(1000));
        self.with_immediate("sp_kg_jev_cache", |conn| {
            conn.execute(
                "INSERT INTO jev_cache(cache_key, op, backend_kind, model, response_json, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(cache_key) DO UPDATE SET
                   op = excluded.op, backend_kind = excluded.backend_kind, model = excluded.model,
                   response_json = excluded.response_json, expires_at = excluded.expires_at",
                params![cache_key, op, backend_kind, model, response_json, expires_at],
            )?;
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM jev_cache", [], |r| r.get(0))?;
            if count > JEV_L2_CACHE_MAX_ENTRIES {
                let excess = count - JEV_L2_CACHE_MAX_ENTRIES;
                conn.execute(
                    "DELETE FROM jev_cache WHERE cache_key IN (
                        SELECT cache_key FROM jev_cache ORDER BY expires_at ASC LIMIT ?1
                    )",
                    params![excess],
                )?;
            }
            Ok(true)
        })
    }

    pub fn get_jev_cache(&self, cache_key: &str) -> Result<Option<String>, KgError> {
        let now = now_ms();
        Ok(self
            .conn
            .query_row(
                "SELECT response_json FROM jev_cache WHERE cache_key = ?1 AND expires_at > ?2",
                params![cache_key, now],
                |r| r.get(0),
            )
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_jev_shadow(
        &self,
        op: &str,
        baseline_choice: &str,
        jev_choice: &str,
        agreement: bool,
        baseline_latency_ms: u64,
        jev_latency_ms: u64,
        jev_confidence: f64,
        tier: &str,
    ) -> Result<(), KgError> {
        let ts = now_iso();
        let b_clean = redact_secrets_and_pii(baseline_choice).text;
        let j_clean = redact_secrets_and_pii(jev_choice).text;
        self.with_immediate("sp_kg_shadow", |conn| {
            conn.execute(
                "INSERT INTO jev_shadow_log(
                    created_at, op, baseline_choice, jev_choice, agreement,
                    baseline_latency_ms, jev_latency_ms, jev_confidence, tier
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    ts,
                    op,
                    b_clean,
                    j_clean,
                    i64::from(agreement),
                    baseline_latency_ms as i64,
                    jev_latency_ms as i64,
                    jev_confidence.clamp(0.0, 1.0),
                    tier
                ],
            )?;
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM jev_shadow_log", [], |r| r.get(0))?;
            if count > JEV_SHADOW_LOG_MAX_ROWS {
                let excess = count - JEV_SHADOW_LOG_MAX_ROWS;
                conn.execute(
                    "DELETE FROM jev_shadow_log WHERE id IN (
                        SELECT id FROM jev_shadow_log ORDER BY id ASC LIMIT ?1
                    )",
                    params![excess],
                )?;
            }
            Ok(())
        })
    }

    pub fn jev_shadow_report(&self) -> Result<JevShadowReport, KgError> {
        let (total, agree, avg_b, avg_j, avg_c): (i64, i64, f64, f64, f64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(agreement), 0),
                    COALESCE(AVG(baseline_latency_ms), 0.0),
                    COALESCE(AVG(jev_latency_ms), 0.0),
                    COALESCE(AVG(jev_confidence), 0.0)
             FROM jev_shadow_log",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        let mut by_op = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT op, COUNT(*) FROM jev_shadow_log GROUP BY op ORDER BY op")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (op, cnt) = row?;
                by_op.insert(op, cnt.max(0) as u64);
            }
        }
        let total_u = total.max(0) as u64;
        let agree_u = agree.max(0) as u64;
        Ok(JevShadowReport {
            total_rows: total_u,
            agreements: agree_u,
            agreement_rate: if total_u == 0 {
                0.0
            } else {
                agree_u as f64 / total_u as f64
            },
            avg_baseline_latency_ms: avg_b,
            avg_jev_latency_ms: avg_j,
            avg_confidence: avg_c,
            by_op,
        })
    }

    pub fn put_tool_output_recall(
        &self,
        cmd: &str,
        exit_code: Option<i32>,
        raw_output: &str,
    ) -> Result<String, KgError> {
        let redacted = redact_secrets_and_pii(raw_output).text;
        let mut blob = redacted.into_bytes();
        if blob.len() > TOOL_RECALL_MAX_ROW_BYTES {
            blob.truncate(TOOL_RECALL_MAX_ROW_BYTES);
        }
        let hash = sha256_hex(&blob);
        let clean_cmd = redact_secrets_and_pii(cmd).text;
        let ts = now_iso();
        self.with_immediate("sp_kg_tool_recall", |conn| {
            conn.execute(
                "INSERT INTO tool_output_recall(hash, cmd, exit_code, raw_blob, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(hash) DO UPDATE SET created_at = excluded.created_at",
                params![hash, clean_cmd, exit_code, blob, ts],
            )?;
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM tool_output_recall", [], |r| r.get(0))?;
            if count > TOOL_RECALL_MAX_ROWS {
                let excess = count - TOOL_RECALL_MAX_ROWS;
                conn.execute(
                    "DELETE FROM tool_output_recall WHERE hash IN (
                        SELECT hash FROM tool_output_recall ORDER BY created_at ASC LIMIT ?1
                    )",
                    params![excess],
                )?;
            }
            Ok(())
        })?;
        Ok(hash)
    }

    pub fn get_tool_output_recall(&self, hash: &str) -> Result<Option<ToolRecallEntry>, KgError> {
        Ok(self
            .conn
            .query_row(
                "SELECT hash, cmd, exit_code, raw_blob, created_at FROM tool_output_recall WHERE hash = ?1",
                params![hash],
                |r| {
                    Ok(ToolRecallEntry {
                        hash: r.get(0)?,
                        cmd: r.get(1)?,
                        exit_code: r.get(2)?,
                        raw_blob: r.get(3)?,
                        created_at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn record_episodic_turn(
        &self,
        bot_slug: &str,
        session_id: &str,
        role: &str,
        raw_content: &str,
    ) -> Result<EpisodicTurn, KgError> {
        let content_redacted = redact_secrets_and_pii(raw_content).text;
        let content_hash = format!("sha256:{}", sha256_hex(content_redacted.as_bytes()));
        let ts = now_iso();
        let id = self.with_immediate("sp_kg_episodic", |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO episodic_turns(bot_slug, session_id, role, content_hash, content_redacted, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![bot_slug, session_id, role, content_hash, content_redacted, ts],
            )?;
            let id: i64 = conn.query_row(
                "SELECT id FROM episodic_turns WHERE content_hash = ?1",
                params![content_hash],
                |r| r.get(0),
            )?;
            Ok(id)
        })?;
        Ok(EpisodicTurn {
            id,
            bot_slug: bot_slug.to_string(),
            session_id: session_id.to_string(),
            role: role.to_string(),
            content_hash,
            content_redacted,
            created_at: ts,
        })
    }

    pub fn search_episodic_turns(
        &self,
        bot_slug: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<EpisodicTurn>, KgError> {
        let fts_q = fts_escape_query(query);
        if fts_q.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.bot_slug, e.session_id, e.role, e.content_hash, e.content_redacted, e.created_at
             FROM episodic_fts f
             JOIN episodic_turns e ON e.id = f.rowid
             WHERE episodic_fts MATCH ?1 AND e.bot_slug = ?2
             ORDER BY bm25(episodic_fts)
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![fts_q, bot_slug, limit as i64], |r| {
            Ok(EpisodicTurn {
                id: r.get(0)?,
                bot_slug: r.get(1)?,
                session_id: r.get(2)?,
                role: r.get(3)?,
                content_hash: r.get(4)?,
                content_redacted: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Acquire a fenced lease in `kg_leases` with monotonic `lease_epoch` and immediate
    /// dead-PID reaping. Scoped in-process by `(canonical_db_path, lease_key)`.
    pub fn try_acquire_kg_lease(
        &self,
        lease_key: &str,
        ttl_ms: i64,
    ) -> Result<Option<u64>, KgError> {
        let now = now_ms();
        let pid = std::process::id() as i64;
        let scoped_key = (self.instance_key.clone(), lease_key.to_string());
        self.with_immediate("sp_kg_lease", |conn| {
            let existing: Option<(i64, i64, i64)> = conn
                .query_row(
                    "SELECT owner_pid, lease_epoch, expires_at FROM kg_leases WHERE lease_key = ?1",
                    params![lease_key],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let mut prev_epoch = 0i64;
            let mut reaped_dead = false;
            if let Some((owner_pid, epoch, expires_at)) = existing {
                prev_epoch = epoch;
                if expires_at > now && owner_pid != pid {
                    let alive =
                        owner_pid > 0 && u32::try_from(owner_pid).ok().is_some_and(is_pid_alive);
                    if alive {
                        return Ok(None);
                    }
                    reaped_dead = true;
                }
            }
            let mut held = kg_in_proc_leases()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if held.contains_key(&scoped_key) {
                if !reaped_dead && existing.is_some_and(|(op, _, exp)| exp > now && op == pid) {
                    return Ok(None);
                }
                held.remove(&scoped_key);
            }
            let next_epoch = prev_epoch.saturating_add(1).max(1);
            conn.execute(
                "INSERT INTO kg_leases(lease_key, owner_pid, lease_epoch, expires_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(lease_key) DO UPDATE SET
                   owner_pid = excluded.owner_pid,
                   lease_epoch = excluded.lease_epoch,
                   expires_at = excluded.expires_at",
                params![lease_key, pid, next_epoch, now + ttl_ms],
            )?;
            held.insert(scoped_key, std::thread::current().id());
            Ok(Some(next_epoch as u64))
        })
    }

    pub fn release_kg_lease(&self, lease_key: &str) -> Result<(), KgError> {
        let pid = std::process::id() as i64;
        let me = std::thread::current().id();
        let scoped_key = (self.instance_key.clone(), lease_key.to_string());
        self.with_immediate("sp_kg_release_lease", |conn| {
            let mut held = kg_in_proc_leases()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(&owner_tid) = held.get(&scoped_key) {
                if owner_tid != me {
                    return Ok(());
                }
            }
            conn.execute(
                "DELETE FROM kg_leases WHERE lease_key = ?1 AND owner_pid = ?2",
                params![lease_key, pid],
            )?;
            if held.get(&scoped_key).copied() == Some(me) {
                held.remove(&scoped_key);
            }
            Ok(())
        })
    }

    pub fn verify_kg_lease_epoch(
        &self,
        lease_key: &str,
        expected_epoch: u64,
    ) -> Result<bool, KgError> {
        let pid = std::process::id() as i64;
        let now = now_ms();
        let row: Option<(i64, i64, i64)> = self
            .conn
            .query_row(
                "SELECT owner_pid, lease_epoch, expires_at FROM kg_leases WHERE lease_key = ?1",
                params![lease_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(matches!(
            row,
            Some((owner_pid, epoch, exp))
                if owner_pid == pid && exp > now && epoch as u64 == expected_epoch
        ))
    }
}
