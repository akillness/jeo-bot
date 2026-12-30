//! L2 JEV cache (2,000-entry cap), shadow log (5,000-row ring), tool output recall
//! (200-row / 4 MiB cap), episodic turns (trigger-only FTS5), and fenced `kg_leases`.

use crate::{fts_escape_query, KgDb, KgError};
use jeo_bot_policy::{redact_and_collapse_single_line, redact_secrets_and_pii, sha256_hex};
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

/// `jev_choice` of a call that got no usable answer. It says nothing about agreement.
pub const JEV_CHOICE_UNAVAILABLE: &str = "unavailable";

/// The JEV log of one operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevOpReport {
    pub decisions: u32,
    /// Part of `decisions`, and left out of everything below.
    pub unavailable: u32,
    pub agreed: u32,
    pub p95_ms: Option<u64>,
    /// Tier of the newest answer.
    pub tier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevShadowEntry {
    pub id: i64,
    pub bot_slug: String,
    pub created_at: String,
    pub op: String,
    pub baseline_choice: String,
    pub jev_choice: String,
    pub agreement: bool,
    pub baseline_latency_ms: u64,
    pub jev_latency_ms: u64,
    pub jev_confidence: f64,
    pub tier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRecallSummary {
    pub hash: String,
    pub bot_slug: String,
    pub cmd: String,
    pub exit_code: Option<i32>,
    pub raw_bytes: usize,
    pub created_at: String,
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
    /// Store an L2 JEV cache entry (2,000-entry cap) scoped to `bot_slug`.
    /// NEVER caches `P0` enforce decisions, errors, or payloads with redacted secrets.
    #[allow(clippy::too_many_arguments)]
    pub fn put_jev_cache(
        &self,
        cache_key: &str,
        bot_slug: &str,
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
        let _ = self.ensure_quota_headroom()?;
        let expires_at = now_ms().saturating_add(ttl_secs.saturating_mul(1000));
        self.with_immediate("sp_kg_jev_cache", |conn| {
            conn.execute(
                "INSERT INTO jev_cache(cache_key, bot_slug, op, backend_kind, model, response_json, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(cache_key) DO UPDATE SET
                   bot_slug = excluded.bot_slug,
                   op = excluded.op, backend_kind = excluded.backend_kind, model = excluded.model,
                   response_json = excluded.response_json, expires_at = excluded.expires_at",
                params![
                    cache_key,
                    bot_slug,
                    op,
                    backend_kind,
                    model,
                    response_json,
                    expires_at
                ],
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
        bot_slug: &str,
        op: &str,
        baseline_choice: &str,
        jev_choice: &str,
        agreement: bool,
        baseline_latency_ms: u64,
        jev_latency_ms: u64,
        jev_confidence: f64,
        tier: &str,
    ) -> Result<(), KgError> {
        let _ = self.ensure_quota_headroom()?;
        let ts = now_iso();
        let b_clean = redact_and_collapse_single_line(baseline_choice);
        let j_clean = redact_and_collapse_single_line(jev_choice);
        self.with_immediate("sp_kg_shadow", |conn| {
            conn.execute(
                "INSERT INTO jev_shadow_log(
                    bot_slug, created_at, op, baseline_choice, jev_choice, agreement,
                    baseline_latency_ms, jev_latency_ms, jev_confidence, tier
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    bot_slug,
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
        type Totals = (i64, i64, i64, f64, f64, f64);
        // A call without an answer neither agrees nor disagrees.
        let (total, answered, agree, avg_b, avg_j, avg_c): Totals = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(jev_choice <> ?1), 0),
                    COALESCE(SUM(agreement AND jev_choice <> ?1), 0),
                    COALESCE(AVG(baseline_latency_ms), 0.0),
                    COALESCE(AVG(jev_latency_ms), 0.0),
                    COALESCE(AVG(jev_confidence), 0.0)
             FROM jev_shadow_log",
            [JEV_CHOICE_UNAVAILABLE],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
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
            agreement_rate: if answered <= 0 {
                0.0
            } else {
                agree_u as f64 / answered as f64
            },
            avg_baseline_latency_ms: avg_b,
            avg_jev_latency_ms: avg_j,
            avg_confidence: avg_c,
            by_op,
        })
    }

    /// The log of one operation over the last `days` days. The log keeps the newest
    /// `JEV_SHADOW_LOG_MAX_ROWS` rows of all operations together.
    pub fn jev_shadow_report_for_op(&self, op: &str, days: u32) -> Result<JevOpReport, KgError> {
        let mut stmt = self.conn.prepare(
            "SELECT jev_choice, agreement, jev_latency_ms, tier FROM jev_shadow_log
             WHERE op = ?1 AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2)
             ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![op, format!("-{days} days")], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? != 0,
                r.get::<_, i64>(2)?.max(0) as u64,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut report = JevOpReport::default();
        let mut times = Vec::new();
        for row in rows {
            let (choice, agreed, latency_ms, tier) = row?;
            report.decisions += 1;
            if choice == JEV_CHOICE_UNAVAILABLE {
                report.unavailable += 1;
                continue;
            }
            report.agreed += u32::from(agreed);
            report.tier.get_or_insert(tier);
            times.push(latency_ms);
        }
        times.sort_unstable();
        // Nearest rank, so that a handful of calls does not hide the slowest one.
        let rank = (times.len() * 95).div_ceil(100);
        report.p95_ms = rank.checked_sub(1).map(|i| times[i]);
        Ok(report)
    }

    pub fn list_recent_jev_shadow(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<JevShadowEntry>, KgError> {
        let lim = limit.clamp(1, 200) as i64;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(JevShadowEntry {
                id: r.get(0)?,
                bot_slug: r.get(1)?,
                created_at: r.get(2)?,
                op: r.get(3)?,
                baseline_choice: r.get(4)?,
                jev_choice: r.get(5)?,
                agreement: r.get::<_, i64>(6)? != 0,
                baseline_latency_ms: r.get::<_, i64>(7)?.max(0) as u64,
                jev_latency_ms: r.get::<_, i64>(8)?.max(0) as u64,
                jev_confidence: r.get(9)?,
                tier: r.get(10)?,
            })
        };
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, created_at, op, baseline_choice, jev_choice, agreement,
                        baseline_latency_ms, jev_latency_ms, jev_confidence, tier
                 FROM jev_shadow_log
                 WHERE bot_slug = ?1
                 ORDER BY id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, lim], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, created_at, op, baseline_choice, jev_choice, agreement,
                        baseline_latency_ms, jev_latency_ms, jev_confidence, tier
                 FROM jev_shadow_log
                 ORDER BY id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn list_recent_tool_recalls(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ToolRecallSummary>, KgError> {
        let lim = limit.clamp(1, 200) as i64;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(ToolRecallSummary {
                hash: r.get(0)?,
                bot_slug: r.get(1)?,
                cmd: r.get(2)?,
                exit_code: r.get(3)?,
                raw_bytes: r.get::<_, i64>(4)?.max(0) as usize,
                created_at: r.get(5)?,
            })
        };
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT hash, bot_slug, cmd, exit_code, length(raw_blob), created_at
                 FROM tool_output_recall
                 WHERE bot_slug = ?1
                 ORDER BY created_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, lim], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT hash, bot_slug, cmd, exit_code, length(raw_blob), created_at
                 FROM tool_output_recall
                 ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn evolve_watermark(&self) -> Result<(i64, i64, i64, i64), KgError> {
        let skill_tr: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM skill_transitions",
            [],
            |r| r.get(0),
        )?;
        let onto_ver: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM ontology_versions",
            [],
            |r| r.get(0),
        )?;
        let shadow_id: i64 =
            self.conn
                .query_row("SELECT COALESCE(MAX(id), 0) FROM jev_shadow_log", [], |r| {
                    r.get(0)
                })?;
        let recalls: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM tool_output_recall", [], |r| r.get(0))?;
        Ok((skill_tr, onto_ver, shadow_id, recalls))
    }

    pub fn put_tool_output_recall(
        &self,
        bot_slug: &str,
        cmd: &str,
        exit_code: Option<i32>,
        raw_output: &str,
    ) -> Result<String, KgError> {
        let _ = self.ensure_quota_headroom()?;
        let redacted = redact_secrets_and_pii(raw_output).text;
        let mut blob = redacted.into_bytes();
        if blob.len() > TOOL_RECALL_MAX_ROW_BYTES {
            blob.truncate(TOOL_RECALL_MAX_ROW_BYTES);
        }
        let hash =
            sha256_hex(&format!("{bot_slug}:{}", String::from_utf8_lossy(&blob)).into_bytes());
        let clean_cmd = redact_and_collapse_single_line(cmd);
        let ts = now_iso();
        self.with_immediate("sp_kg_tool_recall", |conn| {
            conn.execute(
                "INSERT INTO tool_output_recall(hash, bot_slug, cmd, exit_code, raw_blob, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(hash) DO UPDATE SET created_at = excluded.created_at",
                params![hash, bot_slug, clean_cmd, exit_code, blob, ts],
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
        if self.contains_active_tombstone(bot_slug, &content_redacted)? {
            return Err(KgError::Tombstoned(
                "episodic turn matches active tombstone".into(),
            ));
        }
        let _ = self.ensure_quota_headroom()?;
        let content_hash = format!("sha256:{}", sha256_hex(content_redacted.as_bytes()));
        let ts = now_iso();
        let id = self.with_immediate("sp_kg_episodic", |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO episodic_turns(bot_slug, session_id, role, content_hash, content_redacted, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![bot_slug, session_id, role, content_hash, content_redacted, ts],
            )?;
            let id: i64 = conn.query_row(
                "SELECT id FROM episodic_turns WHERE bot_slug = ?1 AND content_hash = ?2",
                params![bot_slug, content_hash],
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
                "UPDATE kg_leases SET owner_pid = 0, expires_at = 0
                 WHERE lease_key = ?1 AND owner_pid = ?2",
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

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::ProvenanceTier;

    #[test]
    fn kg_lease_reaps_dead_pid_and_increments_epoch() {
        let db = KgDb::open_in_memory().unwrap();
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let dead_pid = child.id() as i64;
        let _ = child.wait().unwrap();
        let future = now_ms() + 60_000;
        db.conn
            .execute(
                "INSERT INTO kg_leases(lease_key, owner_pid, lease_epoch, expires_at) VALUES ('memory:sec', ?1, 7, ?2)",
                params![dead_pid, future],
            )
            .unwrap();
        // Dead PID must be reaped immediately with monotonic epoch bump (7 -> 8).
        let ep1 = db.try_acquire_kg_lease("memory:sec", 30_000).unwrap();
        assert_eq!(ep1, Some(8));
        assert!(db.verify_kg_lease_epoch("memory:sec", 8).unwrap());
        // Live holder blocks concurrent acquire.
        assert_eq!(db.try_acquire_kg_lease("memory:sec", 30_000).unwrap(), None);
        db.release_kg_lease("memory:sec").unwrap();
        // After release, next epoch advances monotonically (8 -> 9).
        assert_eq!(
            db.try_acquire_kg_lease("memory:sec", 30_000).unwrap(),
            Some(9)
        );
    }

    #[test]
    fn the_log_of_one_operation_leaves_calls_without_an_answer_out() {
        let db = KgDb::open_in_memory().unwrap();
        let log = |op: &str, jev: &str, agreed: bool, ms: u64, tier: &str| {
            db.record_jev_shadow("jeo", op, "tok", jev, agreed, 0, ms, 0.8, tier)
                .unwrap();
        };
        let empty = db.jev_shadow_report_for_op("route-worker", 30).unwrap();
        assert_eq!(empty, JevOpReport::default());
        assert_eq!(db.jev_shadow_report().unwrap().agreement_rate, 0.0);

        log("route-worker", "tok", true, 100, "validated");
        db.conn
            .execute(
                "UPDATE jev_shadow_log SET created_at = '2020-01-01T00:00:00.000Z'",
                [],
            )
            .unwrap();
        for ms in 1..=19 {
            log("route-worker", "tok", true, ms, "unvalidated");
        }
        log("route-worker", "kkom", false, 280, "local_calibrated");
        for _ in 0..3 {
            log("route-worker", JEV_CHOICE_UNAVAILABLE, false, 300, "");
        }
        log("gate-tool", "permit", false, 900, "shadow");

        let got = db.jev_shadow_report_for_op("route-worker", 30).unwrap();
        assert_eq!((got.decisions, got.unavailable, got.agreed), (23, 3, 19));
        assert_eq!(
            got.p95_ms,
            Some(19),
            "19 of 20 answers were at least that fast"
        );
        assert_eq!(got.tier.as_deref(), Some("local_calibrated"));
        // The rate over everything skips the three calls without an answer too.
        let all = db.jev_shadow_report().unwrap();
        assert_eq!((all.total_rows, all.agreements), (25, 20));
        assert!((all.agreement_rate - 20.0 / 22.0).abs() < 1e-9);
    }

    #[test]
    fn episodic_turns_are_bot_scoped_and_honor_tombstones() {
        let db = KgDb::open_in_memory().unwrap();
        let t_a = db
            .record_episodic_turn("bot_a", "s1", "user", "shared project alpha update")
            .unwrap();
        let t_b = db
            .record_episodic_turn("bot_b", "s1", "user", "shared project alpha update")
            .unwrap();
        assert_ne!(t_a.id, t_b.id);
        assert_eq!(
            db.search_episodic_turns("bot_a", "alpha", 5).unwrap().len(),
            1
        );
        assert_eq!(
            db.search_episodic_turns("bot_b", "alpha", 5).unwrap().len(),
            1
        );

        let secret_fact = "FORGOTTEN_DRYRUN_7744";
        db.record_tombstone("bot_a", &jeo_bot_store::normalize_memory_fact(secret_fact))
            .unwrap();
        assert!(matches!(
            db.record_episodic_turn(
                "bot_a",
                "s2",
                "assistant",
                &format!("[dry-run:bot_a:mock/mock] acknowledged: {secret_fact}"),
            ),
            Err(KgError::Tombstoned(_))
        ));
        // Another bot without the tombstone is unaffected.
        assert!(db
            .record_episodic_turn("bot_b", "s2", "user", secret_fact)
            .is_ok());

        // M11 check: eviction strictly skips UserDirect and ChannelVerified even when conf <= 0.60.
        let (_, ty, pr) = db.ensure_bootstrap_ontology("ev").unwrap();
        let ep_ud = db
            .ingest_episode(
                "ev",
                "turn",
                ProvenanceTier::UserDirect,
                "u",
                "ud-key",
                "ud",
            )
            .unwrap();
        let ep_cv = db
            .ingest_episode(
                "ev",
                "room_msg",
                ProvenanceTier::ChannelVerified,
                "c",
                "cv-key",
                "cv",
            )
            .unwrap();
        let ep_mi = db
            .ingest_episode(
                "ev",
                "turn",
                ProvenanceTier::ModelInferred,
                "m",
                "mi-key",
                "mi",
            )
            .unwrap();
        let e_ud = db
            .upsert_entity(
                "ev",
                "OwnerLow",
                &ty,
                "owner low conf",
                &[],
                5000,
                ProvenanceTier::UserDirect,
                Some(&ep_ud.id),
            )
            .unwrap();
        let e_cv = db
            .upsert_entity(
                "ev",
                "ChanLow",
                &ty,
                "channel low conf",
                &[],
                5000,
                ProvenanceTier::ChannelVerified,
                Some(&ep_cv.id),
            )
            .unwrap();
        let e_mi = db
            .upsert_entity(
                "ev",
                "ModelLow",
                &ty,
                "model low conf",
                &[],
                4000,
                ProvenanceTier::ModelInferred,
                Some(&ep_mi.id),
            )
            .unwrap();
        let e_linked = db
            .upsert_entity(
                "ev",
                "ModelLinkedToOwner",
                &ty,
                "linked",
                &[],
                3000,
                ProvenanceTier::ModelInferred,
                Some(&ep_mi.id),
            )
            .unwrap();
        db.upsert_relation(
            "ev",
            &e_ud.id,
            &pr,
            &e_linked.id,
            None,
            None,
            10_000,
            ProvenanceTier::UserDirect,
            Some(&ep_ud.id),
            "owner link",
        )
        .unwrap();
        let evicted = db.evict_low_confidence_model_inferred(10).unwrap();
        assert_eq!(evicted, 1);
        let remaining: Vec<String> = {
            let mut stmt = db
                .conn
                .prepare("SELECT id FROM kg_entities WHERE bot_slug = 'ev' ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert!(remaining.contains(&e_ud.id));
        assert!(remaining.contains(&e_cv.id));
        assert!(remaining.contains(&e_linked.id));
        assert!(!remaining.contains(&e_mi.id));
    }

    #[test]
    fn m3_episodic_quota_leaves_headroom_for_forget() {
        let db = KgDb::open_in_memory_with_max_pages(120).unwrap();
        let marker = "QUOTA_FORGET_ME_8822";
        let _ = db
            .record_episodic_turn("q", "s0", "user", &format!("keep marker {marker}"))
            .unwrap();
        let pad = "a".repeat(1500);
        let mut saw_quota = false;
        for i in 0..120 {
            match db.record_episodic_turn("q", "s1", "user", &format!("turn-{i} {pad}")) {
                Ok(_) => {}
                Err(KgError::QuotaExceeded(_)) => {
                    saw_quota = true;
                    break;
                }
                Err(e) => panic!("unexpected error under quota pressure: {e}"),
            }
        }
        let _ = saw_quota;
        // Forget MUST succeed without hitting SQLITE_FULL / "database or disk is full".
        let rep = db.forget_by_normalized_key("q", marker).unwrap();
        assert!(!rep.tombstone_key_hash.is_empty());
    }
}
