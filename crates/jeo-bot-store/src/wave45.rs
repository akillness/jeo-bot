//! Wave 4.5A additive SQLite v9 schema & CRUD operations:
//! - `sentinel_approvals` (D1)
//! - `turn_taint_state` (D1)
//! - `vault_entries` (D3 — metadata ONLY, zero secret columns!)
//! - `activity_log` (D4 — append-only SHA-256 hash chain)
//! - `spaces` (D4)
//! - `goals` (D4)
//! - `browser_profiles` & `browser_sessions` (D5)

use crate::{now_iso, StateDb, StoreError};
use jeo_bot_policy::{redact_secrets, sha256_hex};
use jeo_bot_types::{
    ActivityChainVerification, ActivityLogEntry, ApprovalDecisionStatus, ApprovalScope,
    BrowserProfileRecord, BrowserSessionRecord, GoalCriterion, GoalMilestone, GoalRecord,
    GoalStatus, SafetyVerdict, SandboxMode, SentinelApprovalRecord, SpaceRecord, TurnTaintRecord,
    VaultEntryMetadata,
};
use rusqlite::{params, OptionalExtension, Row};
use std::str::FromStr;

pub const ACTIVITY_GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

pub(crate) const SCHEMA_V9_SQL: &str = "
CREATE TABLE IF NOT EXISTS sentinel_approvals (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    action TEXT NOT NULL,
    resource TEXT NOT NULL DEFAULT '',
    space_slug TEXT,
    bot_slug TEXT,
    session_id TEXT,
    provenance_tier TEXT NOT NULL DEFAULT 'untrusted',
    tainted INTEGER NOT NULL DEFAULT 0,
    risk_bps INTEGER NOT NULL DEFAULT 0,
    summary TEXT NOT NULL DEFAULT '',
    scope TEXT NOT NULL DEFAULT 'once',
    status TEXT NOT NULL DEFAULT 'pending',
    consumed INTEGER NOT NULL DEFAULT 0,
    decided_by TEXT,
    decision_note TEXT,
    expires_at TEXT,
    receipt_hash TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_status
    ON sentinel_approvals(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_scope
    ON sentinel_approvals(status, category, action, session_id, space_slug);

CREATE TABLE IF NOT EXISTS turn_taint_state (
    session_id TEXT PRIMARY KEY,
    provenance_tier TEXT NOT NULL,
    source TEXT NOT NULL,
    tainted INTEGER NOT NULL DEFAULT 1,
    risk_bps INTEGER NOT NULL DEFAULT 0,
    reason TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS vault_entries (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL DEFAULT 'default',
    scope TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    origin_pin TEXT,
    storage_backend TEXT NOT NULL,
    revocation_generation INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_vault_entries_space
    ON vault_entries(space_slug, kind, revoked_at);

CREATE TABLE IF NOT EXISTS activity_log (
    seq INTEGER PRIMARY KEY,
    prev_hash TEXT NOT NULL,
    entry_hash TEXT NOT NULL,
    space_slug TEXT,
    bot_slug TEXT,
    actor TEXT NOT NULL,
    category TEXT NOT NULL,
    action TEXT NOT NULL,
    provenance_tier TEXT NOT NULL,
    safety_verdict TEXT NOT NULL,
    summary TEXT NOT NULL,
    receipt_hash TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_activity_log_cat_time
    ON activity_log(category, seq DESC);
CREATE INDEX IF NOT EXISTS idx_activity_log_space
    ON activity_log(space_slug, seq DESC);

CREATE TABLE IF NOT EXISTS spaces (
    slug TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    workspace_path TEXT NOT NULL,
    default_bot TEXT,
    access_mode TEXT NOT NULL DEFAULT 'readonly',
    kg_namespace TEXT NOT NULL,
    browser_profile_id TEXT,
    sandbox_mode TEXT NOT NULL DEFAULT 'auto',
    archived INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS goals (
    slug TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL DEFAULT 'default',
    title TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    progress_pct INTEGER NOT NULL DEFAULT 0,
    objective TEXT NOT NULL DEFAULT '',
    criteria_json TEXT NOT NULL DEFAULT '[]',
    milestones_json TEXT NOT NULL DEFAULT '[]',
    item_ids_json TEXT NOT NULL DEFAULT '[]',
    file_path TEXT NOT NULL,
    file_sha256 TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_goals_space_status
    ON goals(space_slug, status);

CREATE TABLE IF NOT EXISTS browser_profiles (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL UNIQUE,
    profile_dir TEXT NOT NULL,
    mode_octal TEXT NOT NULL DEFAULT '0700',
    reset_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS browser_sessions (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    last_url TEXT NOT NULL DEFAULT '',
    engine TEXT NOT NULL DEFAULT 'http',
    safety_verdict TEXT NOT NULL DEFAULT 'allow',
    tainted INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_browser_sessions_space
    ON browser_sessions(space_slug, updated_at DESC);
";

#[derive(Debug, Clone)]
pub struct NewActivityEvent {
    pub space_slug: Option<String>,
    pub bot_slug: Option<String>,
    pub actor: String,
    pub category: String,
    pub action: String,
    pub provenance_tier: String,
    pub safety_verdict: String,
    pub summary: String,
    pub receipt_hash: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn compute_activity_hash(
    seq: i64,
    prev_hash: &str,
    space_slug: Option<&str>,
    bot_slug: Option<&str>,
    actor: &str,
    category: &str,
    action: &str,
    provenance_tier: &str,
    safety_verdict: &str,
    summary: &str,
    receipt_hash: Option<&str>,
    created_at: &str,
) -> String {
    let payload = format!(
        "v1|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        seq,
        prev_hash,
        space_slug.unwrap_or(""),
        bot_slug.unwrap_or(""),
        actor,
        category,
        action,
        provenance_tier,
        safety_verdict,
        summary,
        receipt_hash.unwrap_or(""),
        created_at
    );
    sha256_hex(payload.as_bytes())
}

fn row_to_sentinel(row: &Row<'_>) -> rusqlite::Result<SentinelApprovalRecord> {
    let scope_s: String = row.get(11)?;
    let status_s: String = row.get(12)?;
    Ok(SentinelApprovalRecord {
        id: row.get(0)?,
        category: row.get(1)?,
        action: row.get(2)?,
        resource: row.get(3)?,
        space_slug: row.get(4)?,
        bot_slug: row.get(5)?,
        session_id: row.get(6)?,
        provenance_tier: row.get(7)?,
        tainted: row.get::<_, i64>(8)? != 0,
        risk_bps: row.get::<_, i64>(9)?.clamp(0, 10_000) as u16,
        summary: row.get(10)?,
        scope: ApprovalScope::from_str(&scope_s).unwrap_or(ApprovalScope::Once),
        status: ApprovalDecisionStatus::from_str(&status_s)
            .unwrap_or(ApprovalDecisionStatus::Pending),
        consumed: row.get::<_, i64>(13)? != 0,
        decided_by: row.get(14)?,
        decision_note: row.get(15)?,
        expires_at: row.get(16)?,
        receipt_hash: row.get(17)?,
        created_at: row.get(18)?,
        updated_at: row.get(19)?,
    })
}

fn row_to_vault(row: &Row<'_>) -> rusqlite::Result<VaultEntryMetadata> {
    Ok(VaultEntryMetadata {
        id: row.get(0)?,
        space_slug: row.get(1)?,
        scope: row.get(2)?,
        kind: row.get(3)?,
        label: row.get(4)?,
        origin_pin: row.get(5)?,
        storage_backend: row.get(6)?,
        revocation_generation: row.get::<_, i64>(7)?.max(0) as u64,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        revoked_at: row.get(10)?,
    })
}

fn row_to_activity(row: &Row<'_>) -> rusqlite::Result<ActivityLogEntry> {
    Ok(ActivityLogEntry {
        seq: row.get(0)?,
        prev_hash: row.get(1)?,
        entry_hash: row.get(2)?,
        space_slug: row.get(3)?,
        bot_slug: row.get(4)?,
        actor: row.get(5)?,
        category: row.get(6)?,
        action: row.get(7)?,
        provenance_tier: row.get(8)?,
        safety_verdict: row.get(9)?,
        summary: row.get(10)?,
        receipt_hash: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn row_to_space(row: &Row<'_>) -> rusqlite::Result<SpaceRecord> {
    let sm_s: String = row.get(7)?;
    Ok(SpaceRecord {
        slug: row.get(0)?,
        display_name: row.get(1)?,
        workspace_path: row.get(2)?,
        default_bot: row.get(3)?,
        access_mode: row.get(4)?,
        kg_namespace: row.get(5)?,
        browser_profile_id: row.get(6)?,
        sandbox_mode: SandboxMode::from_str(&sm_s).unwrap_or(SandboxMode::Auto),
        archived: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_goal(row: &Row<'_>) -> rusqlite::Result<GoalRecord> {
    let st_s: String = row.get(3)?;
    let crit_s: String = row.get(6)?;
    let ms_s: String = row.get(7)?;
    let items_s: String = row.get(8)?;
    Ok(GoalRecord {
        slug: row.get(0)?,
        space_slug: row.get(1)?,
        title: row.get(2)?,
        status: GoalStatus::from_str(&st_s).unwrap_or(GoalStatus::Active),
        progress_pct: row.get::<_, i64>(4)?.clamp(0, 100) as u8,
        objective: row.get(5)?,
        criteria: serde_json::from_str::<Vec<GoalCriterion>>(&crit_s).unwrap_or_default(),
        milestones: serde_json::from_str::<Vec<GoalMilestone>>(&ms_s).unwrap_or_default(),
        item_ids: serde_json::from_str::<Vec<String>>(&items_s).unwrap_or_default(),
        file_path: row.get(9)?,
        file_sha256: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn parse_safety_verdict(s: &str) -> SafetyVerdict {
    match s {
        "quarantine_fence" => SafetyVerdict::QuarantineFence,
        "require_approval" => SafetyVerdict::RequireApproval,
        "deny" => SafetyVerdict::Deny,
        _ => SafetyVerdict::Allow,
    }
}

impl StateDb {
    // ---- D1: Sentinel Approvals ----

    pub fn insert_sentinel_approval(&self, rec: &SentinelApprovalRecord) -> Result<(), StoreError> {
        let clean_summary = redact_secrets(&rec.summary).text;
        self.conn.execute(
            "INSERT INTO sentinel_approvals(
                id, category, action, resource, space_slug, bot_slug, session_id,
                provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
            params![
                rec.id,
                rec.category,
                rec.action,
                rec.resource,
                rec.space_slug,
                rec.bot_slug,
                rec.session_id,
                rec.provenance_tier,
                i64::from(rec.tainted),
                i64::from(rec.risk_bps),
                clean_summary,
                rec.scope.as_str(),
                rec.status.as_str(),
                i64::from(rec.consumed),
                rec.decided_by,
                rec.decision_note,
                rec.expires_at,
                rec.receipt_hash,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_sentinel_approval(
        &self,
        id: &str,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, category, action, resource, space_slug, bot_slug, session_id,
                        provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                        decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
                 FROM sentinel_approvals WHERE id = ?1",
                params![id],
                row_to_sentinel,
            )
            .optional()?)
    }

    pub fn expire_stale_sentinel_approvals(&self) -> Result<usize, StoreError> {
        let now = now_iso();
        Ok(self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = 'expired', updated_at = ?1
             WHERE status IN ('pending', 'approved')
               AND expires_at IS NOT NULL
               AND expires_at <= ?1",
            params![now],
        )?)
    }

    pub fn list_sentinel_approvals(
        &self,
        status: Option<ApprovalDecisionStatus>,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SentinelApprovalRecord>, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        let cap = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, category, action, resource, space_slug, bot_slug, session_id,
                    provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                    decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
             FROM sentinel_approvals
             WHERE (?1 IS NULL OR status = ?1)
               AND (?2 IS NULL OR space_slug = ?2)
             ORDER BY created_at DESC
             LIMIT ?3",
        )?;
        let st_s = status.map(|s| s.as_str().to_string());
        let rows = stmt.query_map(params![st_s, space_slug, cap], row_to_sentinel)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn decide_sentinel_approval(
        &self,
        id: &str,
        approve: bool,
        scope: ApprovalScope,
        decided_by: &str,
        note: Option<&str>,
        expires_at: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        let status = if approve {
            ApprovalDecisionStatus::Approved
        } else {
            ApprovalDecisionStatus::Denied
        };
        let now = now_iso();
        let clean_note = note.map(|n| redact_secrets(n).text);
        let changed = self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = ?2, scope = ?3, decided_by = ?4, decision_note = ?5,
                 expires_at = ?6, updated_at = ?7
             WHERE id = ?1 AND status = 'pending'",
            params![
                id,
                status.as_str(),
                scope.as_str(),
                decided_by,
                clean_note,
                expires_at,
                now
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_sentinel_approval(id)
    }

    /// Finds an active approved grant matching `(category, action)` and scope (`Once`, `Session`, `Space`, `Timed15m`).
    /// Atomically marks `Once` grants consumed inside `BEGIN IMMEDIATE` so they cannot be replayed.
    pub fn consume_matching_sentinel_approval(
        &self,
        category: &str,
        action: &str,
        session_id: Option<&str>,
        space_slug: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        self.with_savepoint("sp_sentinel_consume", |conn| {
            let now = now_iso();
            conn.execute(
                "UPDATE sentinel_approvals
                 SET status = 'expired', updated_at = ?1
                 WHERE status = 'approved' AND expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )?;
            let mut stmt = conn.prepare(
                "SELECT id, category, action, resource, space_slug, bot_slug, session_id,
                        provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                        decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
                 FROM sentinel_approvals
                 WHERE status = 'approved'
                   AND consumed = 0
                   AND category = ?1
                   AND action = ?2
                 ORDER BY updated_at DESC
                 LIMIT 50",
            )?;
            let rows = stmt.query_map(params![category, action], row_to_sentinel)?;
            let mut matched: Option<SentinelApprovalRecord> = None;
            for r in rows {
                let rec = r?;
                let ok = match rec.scope {
                    ApprovalScope::Once | ApprovalScope::Timed15m => {
                        rec.session_id.is_none()
                            || rec.session_id.as_deref() == session_id
                            || (rec.space_slug.is_some() && rec.space_slug.as_deref() == space_slug)
                    }
                    ApprovalScope::Session => {
                        session_id.is_some() && rec.session_id.as_deref() == session_id
                    }
                    ApprovalScope::Space => {
                        space_slug.is_some() && rec.space_slug.as_deref() == space_slug
                    }
                };
                if ok {
                    matched = Some(rec);
                    break;
                }
            }
            if let Some(ref mut rec) = matched {
                if rec.scope == ApprovalScope::Once {
                    conn.execute(
                        "UPDATE sentinel_approvals SET consumed = 1, updated_at = ?2 WHERE id = ?1",
                        params![rec.id, now],
                    )?;
                    rec.consumed = true;
                }
            }
            Ok(matched)
        })
    }

    // ---- D1: Turn Taint State ----

    pub fn upsert_turn_taint(&self, rec: &TurnTaintRecord) -> Result<(), StoreError> {
        let now = now_iso();
        self.conn.execute(
            "INSERT INTO turn_taint_state(session_id, provenance_tier, source, tainted, risk_bps, reason, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(session_id) DO UPDATE SET
                provenance_tier = excluded.provenance_tier,
                source = excluded.source,
                tainted = MAX(turn_taint_state.tainted, excluded.tainted),
                risk_bps = MAX(turn_taint_state.risk_bps, excluded.risk_bps),
                reason = excluded.reason,
                updated_at = excluded.updated_at",
            params![
                rec.session_id,
                rec.provenance_tier,
                rec.source,
                i64::from(rec.tainted),
                i64::from(rec.risk_bps),
                redact_secrets(&rec.reason).text,
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_turn_taint(&self, session_id: &str) -> Result<Option<TurnTaintRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT session_id, provenance_tier, source, tainted, risk_bps, reason, updated_at
                 FROM turn_taint_state WHERE session_id = ?1",
                params![session_id],
                |row| {
                    Ok(TurnTaintRecord {
                        session_id: row.get(0)?,
                        provenance_tier: row.get(1)?,
                        source: row.get(2)?,
                        tainted: row.get::<_, i64>(3)? != 0,
                        risk_bps: row.get::<_, i64>(4)?.clamp(0, 10_000) as u16,
                        reason: row.get(5)?,
                        updated_at: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn count_tainted_turns(&self) -> Result<usize, StoreError> {
        let c: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM turn_taint_state WHERE tainted = 1",
            [],
            |r| r.get(0),
        )?;
        Ok(c.max(0) as usize)
    }

    // ---- D3: Vault Metadata (ZERO raw secrets!) ----

    pub fn insert_vault_entry(&self, entry: &VaultEntryMetadata) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO vault_entries(
                id, space_slug, scope, kind, label, origin_pin, storage_backend,
                revocation_generation, created_at, updated_at, revoked_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                entry.id,
                entry.space_slug,
                entry.scope,
                entry.kind,
                redact_secrets(&entry.label).text,
                entry.origin_pin,
                entry.storage_backend,
                entry.revocation_generation as i64,
                entry.created_at,
                entry.updated_at,
                entry.revoked_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_vault_entry(&self, id: &str) -> Result<Option<VaultEntryMetadata>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, scope, kind, label, origin_pin, storage_backend,
                        revocation_generation, created_at, updated_at, revoked_at
                 FROM vault_entries WHERE id = ?1",
                params![id],
                row_to_vault,
            )
            .optional()?)
    }

    pub fn list_vault_entries(
        &self,
        space_slug: Option<&str>,
    ) -> Result<Vec<VaultEntryMetadata>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, scope, kind, label, origin_pin, storage_backend,
                    revocation_generation, created_at, updated_at, revoked_at
             FROM vault_entries
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![space_slug], row_to_vault)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn revoke_vault_entry(&self, id: &str) -> Result<Option<VaultEntryMetadata>, StoreError> {
        let now = now_iso();
        let changed = self.conn.execute(
            "UPDATE vault_entries
             SET revocation_generation = revocation_generation + 1,
                 revoked_at = ?2,
                 updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_vault_entry(id)
    }

    // ---- D4: Append-Only Hash-Chained Activity Log ----

    pub fn append_activity_log(
        &self,
        ev: &NewActivityEvent,
    ) -> Result<ActivityLogEntry, StoreError> {
        self.with_savepoint("sp_activity_append", |conn| {
            let tail: Option<(i64, String)> = conn
                .query_row(
                    "SELECT seq, entry_hash FROM activity_log ORDER BY seq DESC LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (seq, prev_hash) = match tail {
                Some((s, h)) => (s + 1, h),
                None => (1, ACTIVITY_GENESIS_HASH.to_string()),
            };
            let clean_summary = redact_secrets(&ev.summary).text;
            let created_at = now_iso();
            let entry_hash = compute_activity_hash(
                seq,
                &prev_hash,
                ev.space_slug.as_deref(),
                ev.bot_slug.as_deref(),
                &ev.actor,
                &ev.category,
                &ev.action,
                &ev.provenance_tier,
                &ev.safety_verdict,
                &clean_summary,
                ev.receipt_hash.as_deref(),
                &created_at,
            );
            conn.execute(
                "INSERT INTO activity_log(
                    seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![
                    seq,
                    prev_hash,
                    entry_hash,
                    ev.space_slug,
                    ev.bot_slug,
                    ev.actor,
                    ev.category,
                    ev.action,
                    ev.provenance_tier,
                    ev.safety_verdict,
                    clean_summary,
                    ev.receipt_hash,
                    created_at,
                ],
            )?;
            Ok(ActivityLogEntry {
                seq,
                prev_hash,
                entry_hash,
                space_slug: ev.space_slug.clone(),
                bot_slug: ev.bot_slug.clone(),
                actor: ev.actor.clone(),
                category: ev.category.clone(),
                action: ev.action.clone(),
                provenance_tier: ev.provenance_tier.clone(),
                safety_verdict: ev.safety_verdict.clone(),
                summary: clean_summary,
                receipt_hash: ev.receipt_hash.clone(),
                created_at,
            })
        })
    }

    pub fn list_activity_log(
        &self,
        category: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ActivityLogEntry>, StoreError> {
        let cap = limit.clamp(1, 1000) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
             FROM activity_log
             WHERE (?1 IS NULL OR category = ?1)
               AND (?2 IS NULL OR space_slug = ?2)
               AND (?3 IS NULL OR bot_slug = ?3)
             ORDER BY seq DESC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![category, space_slug, bot_slug, cap],
            row_to_activity,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Walks the entire `activity_log` chain verifying monotonic `seq` (no deletions/gaps),
    /// `prev_hash` linkage, and exact SHA-256 `entry_hash` recomputation.
    pub fn verify_activity_chain(&self) -> Result<ActivityChainVerification, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
             FROM activity_log
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], row_to_activity)?;
        let mut expected_seq = 1i64;
        let mut expected_prev = ACTIVITY_GENESIS_HASH.to_string();
        let mut checked = 0usize;
        for r in rows {
            let e = r?;
            checked += 1;
            if e.seq != expected_seq {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!(
                        "sequence gap or deletion detected: expected seq {expected_seq}, got {}",
                        e.seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
            if e.prev_hash != expected_prev {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!("prev_hash mismatch at seq {}", e.seq)),
                    tip_hash: Some(expected_prev),
                });
            }
            let computed = compute_activity_hash(
                e.seq,
                &e.prev_hash,
                e.space_slug.as_deref(),
                e.bot_slug.as_deref(),
                &e.actor,
                &e.category,
                &e.action,
                &e.provenance_tier,
                &e.safety_verdict,
                &e.summary,
                e.receipt_hash.as_deref(),
                &e.created_at,
            );
            if computed != e.entry_hash {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!("entry_hash tampered at seq {}", e.seq)),
                    tip_hash: Some(e.entry_hash),
                });
            }
            expected_prev = e.entry_hash;
            expected_seq += 1;
        }
        Ok(ActivityChainVerification {
            ok: true,
            entries_checked: checked,
            first_bad_seq: None,
            reason: None,
            tip_hash: Some(expected_prev),
        })
    }

    // ---- D4: Spaces v1 ----

    pub fn insert_space(&self, rec: &SpaceRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO spaces(
                slug, display_name, workspace_path, default_bot, access_mode,
                kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                rec.slug,
                rec.display_name,
                rec.workspace_path,
                rec.default_bot,
                rec.access_mode,
                rec.kg_namespace,
                rec.browser_profile_id,
                rec.sandbox_mode.as_str(),
                i64::from(rec.archived),
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_space(&self, slug: &str) -> Result<Option<SpaceRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT slug, display_name, workspace_path, default_bot, access_mode,
                        kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
                 FROM spaces WHERE slug = ?1",
                params![slug],
                row_to_space,
            )
            .optional()?)
    }

    pub fn list_spaces(&self, include_archived: bool) -> Result<Vec<SpaceRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, display_name, workspace_path, default_bot, access_mode,
                    kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
             FROM spaces
             WHERE (?1 = 1 OR archived = 0)
             ORDER BY slug ASC",
        )?;
        let rows = stmt.query_map(params![i64::from(include_archived)], row_to_space)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn update_space(&self, rec: &SpaceRecord) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE spaces
             SET display_name = ?2, workspace_path = ?3, default_bot = ?4,
                 access_mode = ?5, kg_namespace = ?6, browser_profile_id = ?7,
                 sandbox_mode = ?8, archived = ?9, updated_at = ?10
             WHERE slug = ?1",
            params![
                rec.slug,
                rec.display_name,
                rec.workspace_path,
                rec.default_bot,
                rec.access_mode,
                rec.kg_namespace,
                rec.browser_profile_id,
                rec.sandbox_mode.as_str(),
                i64::from(rec.archived),
                rec.updated_at,
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn archive_space(&self, slug: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE spaces SET archived = 1, updated_at = ?2 WHERE slug = ?1",
            params![slug, now_iso()],
        )?;
        Ok(changed > 0)
    }

    // ---- D4: Goals ----

    pub fn upsert_goal(&self, g: &GoalRecord) -> Result<(), StoreError> {
        let crit_s = serde_json::to_string(&g.criteria)?;
        let ms_s = serde_json::to_string(&g.milestones)?;
        let items_s = serde_json::to_string(&g.item_ids)?;
        self.conn.execute(
            "INSERT INTO goals(
                slug, space_slug, title, status, progress_pct, objective,
                criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(slug) DO UPDATE SET
                space_slug = excluded.space_slug,
                title = excluded.title,
                status = excluded.status,
                progress_pct = excluded.progress_pct,
                objective = excluded.objective,
                criteria_json = excluded.criteria_json,
                milestones_json = excluded.milestones_json,
                item_ids_json = excluded.item_ids_json,
                file_path = excluded.file_path,
                file_sha256 = excluded.file_sha256,
                updated_at = excluded.updated_at",
            params![
                g.slug,
                g.space_slug,
                g.title,
                g.status.as_str(),
                i64::from(g.progress_pct.min(100)),
                g.objective,
                crit_s,
                ms_s,
                items_s,
                g.file_path,
                g.file_sha256,
                g.created_at,
                g.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_goal(&self, slug: &str) -> Result<Option<GoalRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT slug, space_slug, title, status, progress_pct, objective,
                        criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                        created_at, updated_at
                 FROM goals WHERE slug = ?1",
                params![slug],
                row_to_goal,
            )
            .optional()?)
    }

    pub fn list_goals(&self, space_slug: Option<&str>) -> Result<Vec<GoalRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, space_slug, title, status, progress_pct, objective,
                    criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                    created_at, updated_at
             FROM goals
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![space_slug], row_to_goal)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // ---- D5: Browser Profiles & Sessions ----

    pub fn upsert_browser_profile(&self, p: &BrowserProfileRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO browser_profiles(id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(space_slug) DO UPDATE SET
                profile_dir = excluded.profile_dir,
                mode_octal = excluded.mode_octal,
                reset_count = excluded.reset_count,
                updated_at = excluded.updated_at",
            params![
                p.id,
                p.space_slug,
                p.profile_dir,
                p.mode_octal,
                p.reset_count as i64,
                p.created_at,
                p.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_browser_profile_by_space(
        &self,
        space_slug: &str,
    ) -> Result<Option<BrowserProfileRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at
                 FROM browser_profiles WHERE space_slug = ?1",
                params![space_slug],
                |r| {
                    Ok(BrowserProfileRecord {
                        id: r.get(0)?,
                        space_slug: r.get(1)?,
                        profile_dir: r.get(2)?,
                        mode_octal: r.get(3)?,
                        reset_count: r.get::<_, i64>(4)?.max(0) as u64,
                        created_at: r.get(5)?,
                        updated_at: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn list_browser_profiles(&self) -> Result<Vec<BrowserProfileRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at
             FROM browser_profiles ORDER BY space_slug ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(BrowserProfileRecord {
                id: r.get(0)?,
                space_slug: r.get(1)?,
                profile_dir: r.get(2)?,
                mode_octal: r.get(3)?,
                reset_count: r.get::<_, i64>(4)?.max(0) as u64,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn touch_browser_profile_reset(
        &self,
        space_slug: &str,
    ) -> Result<Option<BrowserProfileRecord>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE browser_profiles
             SET reset_count = reset_count + 1, updated_at = ?2
             WHERE space_slug = ?1",
            params![space_slug, now_iso()],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_browser_profile_by_space(space_slug)
    }

    pub fn insert_browser_session(&self, s: &BrowserSessionRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO browser_sessions(id, space_slug, profile_id, last_url, engine, safety_verdict, tainted, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                last_url = excluded.last_url,
                engine = excluded.engine,
                safety_verdict = excluded.safety_verdict,
                tainted = excluded.tainted,
                updated_at = excluded.updated_at",
            params![
                s.id,
                s.space_slug,
                s.profile_id,
                s.last_url,
                s.engine,
                s.safety_verdict.as_str(),
                i64::from(s.tainted),
                s.created_at,
                s.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_browser_sessions(
        &self,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BrowserSessionRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, profile_id, last_url, engine, safety_verdict, tainted, created_at, updated_at
             FROM browser_sessions
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY updated_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![space_slug, cap], |r| {
            let sv_s: String = r.get(5)?;
            Ok(BrowserSessionRecord {
                id: r.get(0)?,
                space_slug: r.get(1)?,
                profile_id: r.get(2)?,
                last_url: r.get(3)?,
                engine: r.get(4)?,
                safety_verdict: parse_safety_verdict(&sv_s),
                tainted: r.get::<_, i64>(6)? != 0,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{random_hex, BotHome, SCHEMA_VERSION};

    fn drop_v9_tables_and_set_version(db: &StateDb, target_ver: i64) {
        let mut sql = String::from(
            "DROP TABLE IF EXISTS browser_sessions;
             DROP TABLE IF EXISTS browser_profiles;
             DROP TABLE IF EXISTS goals;
             DROP TABLE IF EXISTS spaces;
             DROP TABLE IF EXISTS activity_log;
             DROP TABLE IF EXISTS vault_entries;
             DROP TABLE IF EXISTS turn_taint_state;
             DROP TABLE IF EXISTS sentinel_approvals;",
        );
        if target_ver < 8 {
            sql.push_str(
                "DROP TABLE IF EXISTS active_turn_journals;
                 DROP TABLE IF EXISTS webhook_replay_dedup;
                 DROP TABLE IF EXISTS bot_memory_history;
                 DROP TABLE IF EXISTS bot_memory_ops_log;
                 DROP TABLE IF EXISTS bot_home_chats;
                 DROP TABLE IF EXISTS bot_suggestions;
                 DROP TABLE IF EXISTS webhook_calls;
                 DROP TABLE IF EXISTS webhook_hooks;
                 DROP TABLE IF EXISTS connector_reply_outbox;
                 DROP TABLE IF EXISTS external_conversation_links;
                 DROP TABLE IF EXISTS connector_bindings;
                 DELETE FROM state_meta WHERE key IN ('wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');",
            );
        }
        if target_ver < 7 {
            sql.push_str(
                "DROP TABLE IF EXISTS secret_relay_grants;
                 DROP TABLE IF EXISTS bot_mcp_tools;
                 DROP TABLE IF EXISTS plugin_registry_state;
                 DROP TABLE IF EXISTS provider_session_turns;
                 DROP TABLE IF EXISTS provider_sessions;",
            );
        }
        if target_ver < 6 {
            sql.push_str(
                "DROP TABLE IF EXISTS automation_runs;
                 DROP TABLE IF EXISTS automations;
                 DROP TABLE IF EXISTS item_question_answers;
                 DROP TABLE IF EXISTS item_questions;
                 DROP TABLE IF EXISTS item_links;
                 DROP TABLE IF EXISTS item_events;
                 DROP TABLE IF EXISTS items;
                 DROP TABLE IF EXISTS agent_mail;
                 DROP TABLE IF EXISTS worker_dispatches;
                 DROP TABLE IF EXISTS orch_tasks;
                 DROP TABLE IF EXISTS orch_runs;
                 DROP TABLE IF EXISTS managed_worktrees;
                 DELETE FROM state_meta WHERE key = 'wave1_v6_enhancements_v1';",
            );
        }
        sql.push_str(&format!("PRAGMA user_version = {target_ver};"));
        db.conn.execute_batch(&sql).unwrap();
    }

    fn verify_migration_from(source_ver: i64) {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-w45-mig-v{source_ver}-{}",
            random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        assert_eq!(SCHEMA_VERSION, 9);
        db.append_audit_event(
            "test",
            "seed",
            Some("alpha"),
            None,
            serde_json::json!({"keep": true}),
        )
        .unwrap();
        if source_ver >= 7 {
            db.conn
                .execute(
                    "INSERT INTO provider_sessions(id, bot_slug, provider, worktree_path, state, turn_count, created_at, updated_at)
                     VALUES ('sess_keep', 'alpha', 'mock', '/tmp', 'active', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    [],
                )
                .unwrap();
        }
        drop_v9_tables_and_set_version(&db, source_ver);
        drop(db);

        // First open migrates -> v9
        let migrated = home.open_db().unwrap();
        let ver1: i64 = migrated
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver1, 9);
        let integrity: String = migrated
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let kept: i64 = migrated
            .conn
            .query_row(
                "SELECT COUNT(*) FROM bot_audit_events WHERE action = 'seed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        drop(migrated);

        // Second open is strictly idempotent
        let reopened = home.open_db().unwrap();
        let ver2: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, 9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v5_to_v9_lossless() {
        verify_migration_from(5);
    }

    #[test]
    fn migrate_v6_to_v9_lossless() {
        verify_migration_from(6);
    }

    #[test]
    fn migrate_v7_to_v9_lossless() {
        verify_migration_from(7);
    }

    #[test]
    fn migrate_v8_to_v9_lossless() {
        verify_migration_from(8);
    }

    #[test]
    fn activity_log_hash_chain_detects_tampering_and_deletion() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w45-chain-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        for i in 1..=3 {
            db.append_activity_log(&NewActivityEvent {
                space_slug: Some("default".into()),
                bot_slug: Some("alpha".into()),
                actor: "owner".into(),
                category: "safety".into(),
                action: format!("screen_{i}"),
                provenance_tier: "untrusted".into(),
                safety_verdict: "quarantine_fence".into(),
                summary: format!("event {i}"),
                receipt_hash: None,
            })
            .unwrap();
        }
        assert!(db.verify_activity_chain().unwrap().ok);

        // Tamper summary on seq 2
        db.conn
            .execute(
                "UPDATE activity_log SET summary = 'tampered' WHERE seq = 2",
                [],
            )
            .unwrap();
        let v_tamper = db.verify_activity_chain().unwrap();
        assert!(!v_tamper.ok);
        assert_eq!(v_tamper.first_bad_seq, Some(2));

        // Re-seed clean chain and delete middle row to verify gap detection
        db.conn.execute("DELETE FROM activity_log", []).unwrap();
        for i in 1..=3 {
            db.append_activity_log(&NewActivityEvent {
                space_slug: Some("default".into()),
                bot_slug: Some("alpha".into()),
                actor: "owner".into(),
                category: "safety".into(),
                action: format!("clean_{i}"),
                provenance_tier: "user_direct".into(),
                safety_verdict: "allow".into(),
                summary: format!("ok {i}"),
                receipt_hash: None,
            })
            .unwrap();
        }
        db.conn
            .execute("DELETE FROM activity_log WHERE seq = 2", [])
            .unwrap();
        let v_gap = db.verify_activity_chain().unwrap();
        assert!(!v_gap.ok);
        assert_eq!(v_gap.first_bad_seq, Some(3));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
