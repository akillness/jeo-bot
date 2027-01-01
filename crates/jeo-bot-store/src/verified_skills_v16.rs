//! Additive `state.db` v16 schema for Phase S4-B closed-loop verified skill contracts:
//! - `verified_skill_contracts`: bot-local & central verified skill contracts with partial unique
//!   indexes (`scope = 'central'` vs `scope = 'bot_local'`), SHA-256 rollback pointer, separate
//!   `quality_failures` vs `infra_failures` counters, and strict CAS FSM transitions.
//! - `verified_skill_replay_runs`: sandbox replay audit history linked to `contract_id`.

use crate::{now_iso, random_hex, StateDb, StoreError};
use jeo_bot_policy::{
    can_verified_skill_transition, compute_skill_overlap_bps, extract_skill_semantic_terms,
    SkillFailureKind, VerifiedSkillScope, VerifiedSkillState,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

pub(crate) fn create_v16_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS verified_skill_contracts (
            contract_id TEXT PRIMARY KEY,
            scope TEXT NOT NULL,
            owner_bot_slug TEXT,
            skill_slug TEXT NOT NULL,
            content_sha256 TEXT NOT NULL,
            previous_valid_sha256 TEXT,
            contract_json TEXT NOT NULL,
            skill_md TEXT NOT NULL,
            skill_toon TEXT NOT NULL,
            source_run_ids_json TEXT NOT NULL,
            sandbox_backend TEXT NOT NULL,
            last_replay_rubric_bps INTEGER,
            last_replay_delta_bps INTEGER,
            routing_preserved_bps INTEGER,
            revision_count INTEGER NOT NULL DEFAULT 0,
            active_turn_count INTEGER NOT NULL DEFAULT 0,
            quality_failures INTEGER NOT NULL DEFAULT 0,
            infra_failures INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL,
            last_used_at TEXT,
            cooldown_until TEXT,
            promoted_at TEXT,
            updated_at TEXT NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_vsc_central_unique
            ON verified_skill_contracts(skill_slug)
            WHERE scope = 'central';
        CREATE UNIQUE INDEX IF NOT EXISTS idx_vsc_local_unique
            ON verified_skill_contracts(owner_bot_slug, skill_slug)
            WHERE scope = 'bot_local';
        CREATE INDEX IF NOT EXISTS idx_vsc_owner_state
            ON verified_skill_contracts(owner_bot_slug, state);
        CREATE INDEX IF NOT EXISTS idx_vsc_scope_state
            ON verified_skill_contracts(scope, state);

        CREATE TABLE IF NOT EXISTS verified_skill_replay_runs (
            id TEXT PRIMARY KEY,
            contract_id TEXT NOT NULL REFERENCES verified_skill_contracts(contract_id) ON DELETE CASCADE,
            bot_slug TEXT NOT NULL,
            sandbox_backend TEXT NOT NULL,
            enforced INTEGER NOT NULL,
            eval_cases INTEGER NOT NULL,
            d3_stage1_lost INTEGER NOT NULL,
            d3_stage2_preserved_bps INTEGER NOT NULL,
            rubric_bps INTEGER NOT NULL,
            baseline_bps INTEGER NOT NULL,
            comparative_delta_bps INTEGER NOT NULL,
            portability_check INTEGER NOT NULL DEFAULT 0,
            passed INTEGER NOT NULL,
            detail_redacted TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_vsrr_contract
            ON verified_skill_replay_runs(contract_id, created_at DESC);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedSkillContractRecord {
    pub contract_id: String,
    pub scope: String,
    pub owner_bot_slug: Option<String>,
    pub skill_slug: String,
    pub content_sha256: String,
    pub previous_valid_sha256: Option<String>,
    pub contract_json: String,
    pub skill_md: String,
    pub skill_toon: String,
    pub source_run_ids_json: String,
    pub sandbox_backend: String,
    pub last_replay_rubric_bps: Option<u32>,
    pub last_replay_delta_bps: Option<i32>,
    pub routing_preserved_bps: Option<u32>,
    pub revision_count: u32,
    pub active_turn_count: u32,
    pub quality_failures: u32,
    pub infra_failures: u32,
    pub state: String,
    pub last_used_at: Option<String>,
    pub cooldown_until: Option<String>,
    pub promoted_at: Option<String>,
    pub updated_at: String,
}

impl VerifiedSkillContractRecord {
    pub fn quality_sample_count(&self) -> u32 {
        self.active_turn_count.saturating_add(self.quality_failures)
    }

    pub fn quality_failure_rate_bps(&self) -> u32 {
        let total = u64::from(self.quality_sample_count());
        if total == 0 {
            return 0;
        }
        ((u64::from(self.quality_failures) * 10_000) / total) as u32
    }
}

#[derive(Debug, Clone)]
pub struct NewVerifiedSkillContract {
    pub scope: VerifiedSkillScope,
    pub owner_bot_slug: Option<String>,
    pub skill_slug: String,
    pub content_sha256: String,
    pub previous_valid_sha256: Option<String>,
    pub contract_json: String,
    pub skill_md: String,
    pub skill_toon: String,
    pub source_run_ids_json: String,
    pub sandbox_backend: String,
    pub state: VerifiedSkillState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedSkillReplayRecord {
    pub id: String,
    pub contract_id: String,
    pub bot_slug: String,
    pub sandbox_backend: String,
    pub enforced: bool,
    pub eval_cases: u32,
    pub d3_stage1_lost: u32,
    pub d3_stage2_preserved_bps: u32,
    pub rubric_bps: u32,
    pub baseline_bps: u32,
    pub comparative_delta_bps: i32,
    pub portability_check: bool,
    pub passed: bool,
    pub detail_redacted: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewVerifiedSkillReplay {
    pub contract_id: String,
    pub bot_slug: String,
    pub sandbox_backend: String,
    pub enforced: bool,
    pub eval_cases: u32,
    pub d3_stage1_lost: u32,
    pub d3_stage2_preserved_bps: u32,
    pub rubric_bps: u32,
    pub baseline_bps: u32,
    pub comparative_delta_bps: i32,
    pub portability_check: bool,
    pub passed: bool,
    pub detail_redacted: String,
}

#[derive(Debug, Clone, Default)]
pub struct VerifiedSkillTransitionPatch<'a> {
    pub previous_valid_sha256: Option<Option<&'a str>>,
    pub content_sha256: Option<&'a str>,
    pub last_used_at: Option<&'a str>,
    pub cooldown_until: Option<Option<&'a str>>,
    pub promoted_at: Option<&'a str>,
    pub revision_count: Option<u32>,
}

const CONTRACT_COLS: &str = "contract_id, scope, owner_bot_slug, skill_slug, content_sha256,
    previous_valid_sha256, contract_json, skill_md, skill_toon, source_run_ids_json,
    sandbox_backend, last_replay_rubric_bps, last_replay_delta_bps, routing_preserved_bps,
    revision_count, active_turn_count, quality_failures, infra_failures, state,
    last_used_at, cooldown_until, promoted_at, updated_at";

fn row_to_contract(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerifiedSkillContractRecord> {
    Ok(VerifiedSkillContractRecord {
        contract_id: r.get(0)?,
        scope: r.get(1)?,
        owner_bot_slug: r.get(2)?,
        skill_slug: r.get(3)?,
        content_sha256: r.get(4)?,
        previous_valid_sha256: r.get(5)?,
        contract_json: r.get(6)?,
        skill_md: r.get(7)?,
        skill_toon: r.get(8)?,
        source_run_ids_json: r.get(9)?,
        sandbox_backend: r.get(10)?,
        last_replay_rubric_bps: r.get::<_, Option<i64>>(11)?.map(|v| v.max(0) as u32),
        last_replay_delta_bps: r.get::<_, Option<i64>>(12)?.map(|v| v as i32),
        routing_preserved_bps: r.get::<_, Option<i64>>(13)?.map(|v| v.max(0) as u32),
        revision_count: r.get::<_, i64>(14)?.max(0) as u32,
        active_turn_count: r.get::<_, i64>(15)?.max(0) as u32,
        quality_failures: r.get::<_, i64>(16)?.max(0) as u32,
        infra_failures: r.get::<_, i64>(17)?.max(0) as u32,
        state: r.get(18)?,
        last_used_at: r.get(19)?,
        cooldown_until: r.get(20)?,
        promoted_at: r.get(21)?,
        updated_at: r.get(22)?,
    })
}

fn row_to_replay(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerifiedSkillReplayRecord> {
    Ok(VerifiedSkillReplayRecord {
        id: r.get(0)?,
        contract_id: r.get(1)?,
        bot_slug: r.get(2)?,
        sandbox_backend: r.get(3)?,
        enforced: r.get::<_, i64>(4)? != 0,
        eval_cases: r.get::<_, i64>(5)?.max(0) as u32,
        d3_stage1_lost: r.get::<_, i64>(6)?.max(0) as u32,
        d3_stage2_preserved_bps: r.get::<_, i64>(7)?.max(0) as u32,
        rubric_bps: r.get::<_, i64>(8)?.max(0) as u32,
        baseline_bps: r.get::<_, i64>(9)?.max(0) as u32,
        comparative_delta_bps: r.get::<_, i64>(10)? as i32,
        portability_check: r.get::<_, i64>(11)? != 0,
        passed: r.get::<_, i64>(12)? != 0,
        detail_redacted: r.get(13)?,
        created_at: r.get(14)?,
    })
}

impl StateDb {
    pub fn insert_verified_skill_contract(
        &self,
        new: &NewVerifiedSkillContract,
    ) -> Result<VerifiedSkillContractRecord, StoreError> {
        if new.scope == VerifiedSkillScope::Central && new.owner_bot_slug.is_some() {
            return Err(StoreError::InvalidArg(
                "central verified skill contract must have owner_bot_slug = None".into(),
            ));
        }
        if new.scope == VerifiedSkillScope::BotLocal
            && new
                .owner_bot_slug
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(StoreError::InvalidArg(
                "bot_local verified skill contract requires owner_bot_slug".into(),
            ));
        }
        let id = format!("vsc_{}", random_hex(8)?);
        let ts = now_iso();
        let promoted_at = (new.state == VerifiedSkillState::CentralVerified).then_some(ts.as_str());
        self.with_savepoint("sp_insert_vsc", |conn| {
            conn.execute(
                "INSERT INTO verified_skill_contracts(
                    contract_id, scope, owner_bot_slug, skill_slug, content_sha256,
                    previous_valid_sha256, contract_json, skill_md, skill_toon,
                    source_run_ids_json, sandbox_backend, state, promoted_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    id,
                    new.scope.as_str(),
                    new.owner_bot_slug,
                    new.skill_slug,
                    new.content_sha256,
                    new.previous_valid_sha256,
                    new.contract_json,
                    new.skill_md,
                    new.skill_toon,
                    new.source_run_ids_json,
                    new.sandbox_backend,
                    new.state.as_str(),
                    promoted_at,
                    ts
                ],
            )?;
            Ok(())
        })?;
        self.get_verified_skill_contract(&id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("verified skill contract '{id}'")))
    }

    pub fn upsert_central_verified_skill_contract(
        &self,
        source: &VerifiedSkillContractRecord,
        sandbox_backend: &str,
    ) -> Result<VerifiedSkillContractRecord, StoreError> {
        let ts = now_iso();
        if let Some(existing) = self.get_verified_skill_contract_by_slug(
            VerifiedSkillScope::Central,
            None,
            &source.skill_slug,
        )? {
            let prev_sha = if existing.content_sha256 != source.content_sha256 {
                Some(existing.content_sha256.clone())
            } else {
                existing.previous_valid_sha256.clone()
            };
            self.with_savepoint("sp_upsert_central_vsc", |conn| {
                conn.execute(
                    "UPDATE verified_skill_contracts
                     SET content_sha256 = ?1,
                         previous_valid_sha256 = ?2,
                         contract_json = ?3,
                         skill_md = ?4,
                         skill_toon = ?5,
                         source_run_ids_json = ?6,
                         sandbox_backend = ?7,
                         last_replay_rubric_bps = ?8,
                         last_replay_delta_bps = ?9,
                         routing_preserved_bps = ?10,
                         state = 'central_verified',
                         promoted_at = ?11,
                         updated_at = ?11
                     WHERE contract_id = ?12",
                    params![
                        source.content_sha256,
                        prev_sha,
                        source.contract_json,
                        source.skill_md,
                        source.skill_toon,
                        source.source_run_ids_json,
                        sandbox_backend,
                        source.last_replay_rubric_bps.map(i64::from),
                        source.last_replay_delta_bps.map(i64::from),
                        source.routing_preserved_bps.map(i64::from),
                        ts,
                        existing.contract_id
                    ],
                )?;
                Ok(())
            })?;
            return self
                .get_verified_skill_contract(&existing.contract_id)?
                .ok_or_else(|| StoreError::InvalidArg(existing.contract_id));
        }

        let id = format!("vsc_{}", random_hex(8)?);
        self.with_savepoint("sp_insert_central_vsc", |conn| {
            conn.execute(
                "INSERT INTO verified_skill_contracts(
                    contract_id, scope, owner_bot_slug, skill_slug, content_sha256,
                    previous_valid_sha256, contract_json, skill_md, skill_toon,
                    source_run_ids_json, sandbox_backend, last_replay_rubric_bps,
                    last_replay_delta_bps, routing_preserved_bps, state, promoted_at, updated_at
                 ) VALUES (?1, 'central', NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'central_verified', ?13, ?13)",
                params![
                    id,
                    source.skill_slug,
                    source.content_sha256,
                    source.previous_valid_sha256,
                    source.contract_json,
                    source.skill_md,
                    source.skill_toon,
                    source.source_run_ids_json,
                    sandbox_backend,
                    source.last_replay_rubric_bps.map(i64::from),
                    source.last_replay_delta_bps.map(i64::from),
                    source.routing_preserved_bps.map(i64::from),
                    ts
                ],
            )?;
            Ok(())
        })?;
        self.get_verified_skill_contract(&id)?
            .ok_or_else(|| StoreError::InvalidArg(format!("central verified skill '{id}'")))
    }

    pub fn get_verified_skill_contract(
        &self,
        contract_id: &str,
    ) -> Result<Option<VerifiedSkillContractRecord>, StoreError> {
        let sql =
            format!("SELECT {CONTRACT_COLS} FROM verified_skill_contracts WHERE contract_id = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![contract_id], row_to_contract)
            .optional()?)
    }

    pub fn get_verified_skill_contract_by_slug(
        &self,
        scope: VerifiedSkillScope,
        owner_bot_slug: Option<&str>,
        skill_slug: &str,
    ) -> Result<Option<VerifiedSkillContractRecord>, StoreError> {
        match scope {
            VerifiedSkillScope::Central => {
                let sql = format!(
                    "SELECT {CONTRACT_COLS} FROM verified_skill_contracts
                     WHERE scope = 'central' AND skill_slug = ?1"
                );
                Ok(self
                    .conn
                    .query_row(&sql, params![skill_slug], row_to_contract)
                    .optional()?)
            }
            VerifiedSkillScope::BotLocal => {
                let sql = format!(
                    "SELECT {CONTRACT_COLS} FROM verified_skill_contracts
                     WHERE scope = 'bot_local' AND owner_bot_slug = ?1 AND skill_slug = ?2"
                );
                Ok(self
                    .conn
                    .query_row(&sql, params![owner_bot_slug, skill_slug], row_to_contract)
                    .optional()?)
            }
        }
    }

    pub fn list_verified_skill_contracts(
        &self,
        scope_filter: Option<VerifiedSkillScope>,
        owner_bot_slug_filter: Option<&str>,
        state_filter: Option<VerifiedSkillState>,
    ) -> Result<Vec<VerifiedSkillContractRecord>, StoreError> {
        let mut clauses = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(sc) = scope_filter {
            clauses.push(format!("scope = ?{}", values.len() + 1));
            values.push(sc.as_str().to_string().into());
        }
        if let Some(owner) = owner_bot_slug_filter {
            clauses.push(format!("owner_bot_slug = ?{}", values.len() + 1));
            values.push(owner.to_string().into());
        }
        if let Some(st) = state_filter {
            clauses.push(format!("state = ?{}", values.len() + 1));
            values.push(st.as_str().to_string().into());
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT {CONTRACT_COLS} FROM verified_skill_contracts {where_sql} ORDER BY updated_at DESC, skill_slug ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), row_to_contract)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn transition_verified_skill_state_cas(
        &self,
        contract_id: &str,
        expected_state: VerifiedSkillState,
        next_state: VerifiedSkillState,
        patch: &VerifiedSkillTransitionPatch<'_>,
    ) -> Result<VerifiedSkillContractRecord, StoreError> {
        if !can_verified_skill_transition(expected_state, next_state) {
            return Err(StoreError::InvalidArg(format!(
                "invalid verified skill transition {} -> {}",
                expected_state.as_str(),
                next_state.as_str()
            )));
        }
        let ts = now_iso();
        self.with_savepoint("sp_transition_vsc", |conn| {
            let cur_state: Option<String> = conn
                .query_row(
                    "SELECT state FROM verified_skill_contracts WHERE contract_id = ?1",
                    params![contract_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(cur) = cur_state else {
                return Err(StoreError::InvalidArg(format!(
                    "verified skill contract '{contract_id}'"
                )));
            };
            if cur != expected_state.as_str() {
                return Err(StoreError::InvalidArg(format!(
                    "CAS mismatch for '{contract_id}': expected '{}', got '{cur}'",
                    expected_state.as_str()
                )));
            }
            let updated = conn.execute(
                "UPDATE verified_skill_contracts
                 SET state = ?1, updated_at = ?2
                 WHERE contract_id = ?3 AND state = ?4",
                params![next_state.as_str(), ts, contract_id, expected_state.as_str()],
            )?;
            if updated != 1 {
                return Err(StoreError::InvalidArg(format!(
                    "concurrent CAS update failed for '{contract_id}'"
                )));
            }
            if let Some(prev_opt) = patch.previous_valid_sha256 {
                conn.execute(
                    "UPDATE verified_skill_contracts SET previous_valid_sha256 = ?1 WHERE contract_id = ?2",
                    params![prev_opt, contract_id],
                )?;
            }
            if let Some(sha) = patch.content_sha256 {
                conn.execute(
                    "UPDATE verified_skill_contracts SET content_sha256 = ?1 WHERE contract_id = ?2",
                    params![sha, contract_id],
                )?;
            }
            if let Some(used) = patch.last_used_at {
                conn.execute(
                    "UPDATE verified_skill_contracts SET last_used_at = ?1 WHERE contract_id = ?2",
                    params![used, contract_id],
                )?;
            }
            if let Some(cd_opt) = patch.cooldown_until {
                conn.execute(
                    "UPDATE verified_skill_contracts SET cooldown_until = ?1 WHERE contract_id = ?2",
                    params![cd_opt, contract_id],
                )?;
            }
            if let Some(prom) = patch.promoted_at {
                conn.execute(
                    "UPDATE verified_skill_contracts SET promoted_at = ?1 WHERE contract_id = ?2",
                    params![prom, contract_id],
                )?;
            }
            if let Some(rev) = patch.revision_count {
                conn.execute(
                    "UPDATE verified_skill_contracts SET revision_count = ?1 WHERE contract_id = ?2",
                    params![i64::from(rev), contract_id],
                )?;
            }
            Ok(())
        })?;
        self.get_verified_skill_contract(contract_id)?
            .ok_or_else(|| {
                StoreError::InvalidArg(format!("verified skill contract '{contract_id}'"))
            })
    }

    pub fn record_verified_skill_replay_outcome(
        &self,
        replay: &NewVerifiedSkillReplay,
        next_state: Option<VerifiedSkillState>,
        next_revision_count: Option<u32>,
        cooldown_until: Option<&str>,
    ) -> Result<(VerifiedSkillReplayRecord, VerifiedSkillContractRecord), StoreError> {
        let replay_id = format!("vsr_{}", random_hex(8)?);
        let ts = now_iso();
        self.with_savepoint("sp_record_vsc_replay", |conn| {
            let cur_state_raw: Option<String> = conn
                .query_row(
                    "SELECT state FROM verified_skill_contracts WHERE contract_id = ?1",
                    params![replay.contract_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(cur_state_str) = cur_state_raw else {
                return Err(StoreError::InvalidArg(format!(
                    "verified skill contract '{}'",
                    replay.contract_id
                )));
            };
            if let Some(target_state) = next_state {
                let cur_parsed =
                    VerifiedSkillState::from_str(&cur_state_str).map_err(StoreError::InvalidArg)?;
                if cur_parsed != target_state
                    && !can_verified_skill_transition(cur_parsed, target_state)
                {
                    return Err(StoreError::InvalidArg(format!(
                        "invalid replay transition {} -> {}",
                        cur_parsed.as_str(),
                        target_state.as_str()
                    )));
                }
            }
            conn.execute(
                "INSERT INTO verified_skill_replay_runs(
                    id, contract_id, bot_slug, sandbox_backend, enforced, eval_cases,
                    d3_stage1_lost, d3_stage2_preserved_bps, rubric_bps, baseline_bps,
                    comparative_delta_bps, portability_check, passed, detail_redacted, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    replay_id,
                    replay.contract_id,
                    replay.bot_slug,
                    replay.sandbox_backend,
                    i64::from(replay.enforced),
                    i64::from(replay.eval_cases),
                    i64::from(replay.d3_stage1_lost),
                    i64::from(replay.d3_stage2_preserved_bps),
                    i64::from(replay.rubric_bps),
                    i64::from(replay.baseline_bps),
                    i64::from(replay.comparative_delta_bps),
                    i64::from(replay.portability_check),
                    i64::from(replay.passed),
                    replay.detail_redacted,
                    ts
                ],
            )?;
            let eff_state = next_state
                .map(|s| s.as_str().to_string())
                .unwrap_or(cur_state_str);
            conn.execute(
                "UPDATE verified_skill_contracts
                 SET sandbox_backend = ?1,
                     last_replay_rubric_bps = ?2,
                     last_replay_delta_bps = ?3,
                     routing_preserved_bps = ?4,
                     state = ?5,
                     revision_count = COALESCE(?6, revision_count),
                     cooldown_until = COALESCE(?7, cooldown_until),
                     updated_at = ?8
                 WHERE contract_id = ?9",
                params![
                    replay.sandbox_backend,
                    i64::from(replay.rubric_bps),
                    i64::from(replay.comparative_delta_bps),
                    i64::from(replay.d3_stage2_preserved_bps),
                    eff_state,
                    next_revision_count.map(i64::from),
                    cooldown_until,
                    ts,
                    replay.contract_id
                ],
            )?;
            Ok(())
        })?;
        let replay_rec = self.conn.query_row(
            "SELECT id, contract_id, bot_slug, sandbox_backend, enforced, eval_cases,
                    d3_stage1_lost, d3_stage2_preserved_bps, rubric_bps, baseline_bps,
                    comparative_delta_bps, portability_check, passed, detail_redacted, created_at
             FROM verified_skill_replay_runs WHERE id = ?1",
            params![replay_id],
            row_to_replay,
        )?;
        let contract_rec = self
            .get_verified_skill_contract(&replay.contract_id)?
            .ok_or_else(|| StoreError::InvalidArg(replay.contract_id.clone()))?;
        Ok((replay_rec, contract_rec))
    }

    pub fn list_verified_skill_replays(
        &self,
        contract_id: &str,
        limit: usize,
    ) -> Result<Vec<VerifiedSkillReplayRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, contract_id, bot_slug, sandbox_backend, enforced, eval_cases,
                    d3_stage1_lost, d3_stage2_preserved_bps, rubric_bps, baseline_bps,
                    comparative_delta_bps, portability_check, passed, detail_redacted, created_at
             FROM verified_skill_replay_runs
             WHERE contract_id = ?1
             ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![contract_id, limit.max(1) as i64], row_to_replay)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Record an execution outcome on a verified skill contract.
    /// `SkillFailureKind::Infra` increments `infra_failures` ONLY and NEVER touches
    /// `quality_failures` or `active_turn_count`.
    pub fn record_verified_skill_turn_outcome(
        &self,
        contract_id: &str,
        succeeded: bool,
        failure_kind: Option<SkillFailureKind>,
    ) -> Result<VerifiedSkillContractRecord, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_turn_outcome_vsc", |conn| {
            let changed = if succeeded {
                conn.execute(
                    "UPDATE verified_skill_contracts
                     SET active_turn_count = active_turn_count + 1,
                         last_used_at = ?1,
                         updated_at = ?1
                     WHERE contract_id = ?2",
                    params![ts, contract_id],
                )?
            } else {
                match failure_kind.unwrap_or(SkillFailureKind::Quality) {
                    SkillFailureKind::Quality => conn.execute(
                        "UPDATE verified_skill_contracts
                         SET quality_failures = quality_failures + 1,
                             last_used_at = ?1,
                             updated_at = ?1
                         WHERE contract_id = ?2",
                        params![ts, contract_id],
                    )?,
                    SkillFailureKind::Infra => conn.execute(
                        "UPDATE verified_skill_contracts
                         SET infra_failures = infra_failures + 1,
                             updated_at = ?1
                         WHERE contract_id = ?2",
                        params![ts, contract_id],
                    )?,
                }
            };
            if changed == 0 {
                return Err(StoreError::InvalidArg(format!(
                    "verified skill contract '{contract_id}'"
                )));
            }
            Ok(())
        })?;
        self.get_verified_skill_contract(contract_id)?
            .ok_or_else(|| {
                StoreError::InvalidArg(format!("verified skill contract '{contract_id}'"))
            })
    }

    pub fn update_verified_skill_rollback_sha(
        &self,
        contract_id: &str,
        next_sha: &str,
        prev_sha: Option<&str>,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.conn.execute(
            "UPDATE verified_skill_contracts
             SET content_sha256 = ?1, previous_valid_sha256 = ?2, updated_at = ?3
             WHERE contract_id = ?4",
            params![next_sha, prev_sha, ts, contract_id],
        )?;
        Ok(())
    }

    pub fn rollback_verified_skill_to_previous_sha(
        &self,
        contract_id: &str,
    ) -> Result<Option<String>, StoreError> {
        let Some(rec) = self.get_verified_skill_contract(contract_id)? else {
            return Err(StoreError::InvalidArg(format!(
                "verified skill contract '{contract_id}'"
            )));
        };
        let Some(prev) = rec.previous_valid_sha256 else {
            return Ok(None);
        };
        let ts = now_iso();
        self.conn.execute(
            "UPDATE verified_skill_contracts
             SET content_sha256 = ?1, updated_at = ?2
             WHERE contract_id = ?3",
            params![prev, ts, contract_id],
        )?;
        Ok(Some(prev))
    }

    /// Compute HSEG overlap in basis points against all non-retired peer contracts visible to `bot_slug`.
    pub fn find_hseg_overlap_candidates(
        &self,
        bot_slug: &str,
        exclude_contract_id: Option<&str>,
        candidate_tokens: &[String],
    ) -> Result<Vec<(String, String, u32)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT contract_id, scope, skill_slug, contract_json, skill_md
             FROM verified_skill_contracts
             WHERE state != 'retired'
               AND (scope = 'central' OR owner_bot_slug = ?1)",
        )?;
        let rows: Vec<(String, String, String, String, String)> = stmt
            .query_map(params![bot_slug], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let excluded_slug = exclude_contract_id.and_then(|ex_id| {
            rows.iter()
                .find(|(cid, _, _, _, _)| cid == ex_id)
                .map(|(_, _, slug, _, _)| slug.as_str())
        });
        let mut out = Vec::new();
        for (cid, scope, slug, cjson, md) in &rows {
            if exclude_contract_id == Some(cid.as_str()) {
                continue;
            }
            // During debt pruning (exclude_contract_id is Some), do not collide a bot-local
            // contract with its own promoted central twin sharing the same skill_slug.
            if scope == "central" && excluded_slug == Some(slug.as_str()) {
                continue;
            }
            let peer_tokens = extract_skill_semantic_terms(slug, cjson, md);
            let bps = compute_skill_overlap_bps(candidate_tokens, &peer_tokens);
            if bps > 0 {
                out.push((cid.clone(), slug.clone(), bps));
            }
        }
        out.sort_by(|a, b| b.2.cmp(&a.2));
        Ok(out)
    }

    /// Fail-closed forget hook removing any `bot_local` contracts/replays containing `normalized_fact`.
    pub fn forget_verified_skill_contracts_for_bot(
        &self,
        bot_slug: &str,
        normalized_fact: &str,
    ) -> Result<usize, StoreError> {
        let key = normalized_fact.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Ok(0);
        }
        let pattern = format!("%{key}%");
        let deleted = self.with_savepoint("sp_forget_vsc", |conn| {
            let n = conn.execute(
                "DELETE FROM verified_skill_contracts
                 WHERE scope = 'bot_local' AND owner_bot_slug = ?1
                   AND (
                     lower(skill_slug) LIKE ?2
                     OR lower(contract_json) LIKE ?2
                     OR lower(skill_md) LIKE ?2
                     OR lower(skill_toon) LIKE ?2
                     OR lower(source_run_ids_json) LIKE ?2
                   )",
                params![bot_slug, pattern],
            )?;
            let _ = conn.execute(
                "DELETE FROM verified_skill_replay_runs
                 WHERE bot_slug = ?1 AND lower(detail_redacted) LIKE ?2",
                params![bot_slug, pattern],
            )?;
            Ok(n)
        })?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;
    use jeo_bot_policy::CONTRACT_HIGH_FAILURE_RATE_BPS;

    #[test]
    fn lossless_v15_and_v14_to_v16_migrations_preserve_rows() {
        for from_ver in [14i64, 15i64] {
            let dir = std::env::temp_dir()
                .join(format!("jeobts-v{from_ver}-v16-{}", random_hex(6).unwrap()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("state.db");
            {
                let db = StateDb::open(&path).unwrap();
                db.conn
                    .execute(
                        "INSERT INTO agent_runs(id, bot_slug, state, intent_json, started_at, updated_at)
                         VALUES ('run_keep', 'alpha', 'completed', '{\"cap\":\"direct_reply\"}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                        [],
                    )
                    .unwrap();
                if from_ver == 15 {
                    db.conn
                        .execute(
                            "INSERT INTO subagent_runs(id, parent_run_id, owner_bot_slug, role, execution_target, capability_token_sha256, lease_epoch, state, step_budget, steps_used, summary_text, created_at)
                             VALUES ('sub_keep', 'run_keep', 'alpha', 'coder', 'local_sandbox', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 1, 'done', 8, 2, 'ok', '2026-01-01T00:00:00Z')",
                            [],
                        )
                        .unwrap();
                }
                if from_ver == 14 {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS verified_skill_replay_runs;
                             DROP TABLE IF EXISTS verified_skill_contracts;
                             DROP TABLE IF EXISTS subagent_ephemeral_traces;
                             DROP TABLE IF EXISTS subagent_runs;
                             PRAGMA user_version = 14;",
                        )
                        .unwrap();
                } else {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS verified_skill_replay_runs;
                             DROP TABLE IF EXISTS verified_skill_contracts;
                             PRAGMA user_version = 15;",
                        )
                        .unwrap();
                }
            }
            let reopened = StateDb::open(&path).unwrap();
            let ver: i64 = reopened
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
            assert_eq!(SCHEMA_VERSION, 18);
            let runs: i64 = reopened
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM agent_runs WHERE id = 'run_keep'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(runs, 1);
            if from_ver == 15 {
                let subs: i64 = reopened
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM subagent_runs WHERE id = 'sub_keep'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(subs, 1);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn partial_unique_indexes_cas_quality_vs_infra_and_forget() {
        let db = StateDb::open_in_memory().unwrap();
        let rec = db
            .insert_verified_skill_contract(&NewVerifiedSkillContract {
                scope: VerifiedSkillScope::BotLocal,
                owner_bot_slug: Some("alpha".into()),
                skill_slug: "pr-summary".into(),
                content_sha256: "a".repeat(64),
                previous_valid_sha256: Some("b".repeat(64)),
                contract_json: "{\"skill_slug\":\"pr-summary\"}".into(),
                skill_md: "# PR Summary".into(),
                skill_toon: "N:pr-summary".into(),
                source_run_ids_json: "[\"r1\",\"r2\",\"r3\"]".into(),
                sandbox_backend: "seatbelt".into(),
                state: VerifiedSkillState::Drafted,
            })
            .unwrap();

        // Duplicate bot_local slug for same bot fails partial unique index.
        let dup = db.insert_verified_skill_contract(&NewVerifiedSkillContract {
            scope: VerifiedSkillScope::BotLocal,
            owner_bot_slug: Some("alpha".into()),
            skill_slug: "pr-summary".into(),
            content_sha256: "c".repeat(64),
            previous_valid_sha256: None,
            contract_json: "{}".into(),
            skill_md: "# Dup".into(),
            skill_toon: "N:pr-summary".into(),
            source_run_ids_json: "[]".into(),
            sandbox_backend: "seatbelt".into(),
            state: VerifiedSkillState::Drafted,
        });
        assert!(dup.is_err());

        // Same skill_slug is allowed in central scope!
        let central = db
            .insert_verified_skill_contract(&NewVerifiedSkillContract {
                scope: VerifiedSkillScope::Central,
                owner_bot_slug: None,
                skill_slug: "pr-summary".into(),
                content_sha256: "d".repeat(64),
                previous_valid_sha256: None,
                contract_json: "{}".into(),
                skill_md: "# Central".into(),
                skill_toon: "N:pr-summary".into(),
                source_run_ids_json: "[]".into(),
                sandbox_backend: "seatbelt".into(),
                state: VerifiedSkillState::CentralVerified,
            })
            .unwrap();
        assert_eq!(central.owner_bot_slug, None);

        // CAS transition Drafted -> Replaying -> NeedsConfirm -> Active
        let r = db
            .transition_verified_skill_state_cas(
                &rec.contract_id,
                VerifiedSkillState::Drafted,
                VerifiedSkillState::Replaying,
                &VerifiedSkillTransitionPatch::default(),
            )
            .unwrap();
        assert_eq!(r.state, "replaying");
        db.transition_verified_skill_state_cas(
            &rec.contract_id,
            VerifiedSkillState::Replaying,
            VerifiedSkillState::NeedsConfirm,
            &VerifiedSkillTransitionPatch::default(),
        )
        .unwrap();
        db.transition_verified_skill_state_cas(
            &rec.contract_id,
            VerifiedSkillState::NeedsConfirm,
            VerifiedSkillState::Active,
            &VerifiedSkillTransitionPatch::default(),
        )
        .unwrap();

        // 10 Infra failures do not affect quality_failures or quality_failure_rate_bps.
        for _ in 0..10 {
            db.record_verified_skill_turn_outcome(
                &rec.contract_id,
                false,
                Some(SkillFailureKind::Infra),
            )
            .unwrap();
        }
        let after_infra = db
            .get_verified_skill_contract(&rec.contract_id)
            .unwrap()
            .unwrap();
        assert_eq!(after_infra.infra_failures, 10);
        assert_eq!(after_infra.quality_failures, 0);
        assert_eq!(after_infra.quality_failure_rate_bps(), 0);

        // 5 Quality failures reach 10000 bps >= CONTRACT_HIGH_FAILURE_RATE_BPS.
        for _ in 0..5 {
            db.record_verified_skill_turn_outcome(
                &rec.contract_id,
                false,
                Some(SkillFailureKind::Quality),
            )
            .unwrap();
        }
        let after_qual = db
            .get_verified_skill_contract(&rec.contract_id)
            .unwrap()
            .unwrap();
        assert_eq!(after_qual.quality_failures, 5);
        assert!(after_qual.quality_failure_rate_bps() >= CONTRACT_HIGH_FAILURE_RATE_BPS);

        // Rollback restores previous_valid_sha256.
        let rolled = db
            .rollback_verified_skill_to_previous_sha(&rec.contract_id)
            .unwrap();
        assert_eq!(
            rolled.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );

        // Forget scrubs matching bot_local contract.
        let removed = db
            .forget_verified_skill_contracts_for_bot("alpha", "pr-summary")
            .unwrap();
        assert_eq!(removed, 1);
        assert!(db
            .get_verified_skill_contract(&rec.contract_id)
            .unwrap()
            .is_none());
    }
}
