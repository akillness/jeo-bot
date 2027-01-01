//! Additive `state.db` v17 schema for Phase S4-C remote PC companion link:
//! - `pc_companion_devices`: paired PCs with strict `PcPermissions` JSON, SHA-256 bearer hash,
//!   shared folder hash, and device FSM (`pairing | online | offline | revoked`).
//! - `pc_companion_parted`: parted device reconnect memory capped at `MAX_PARTED_DEVICES` (200).
//! - `pc_companion_pair_codes`: hashed 8-char Crockford pairing codes with 5-attempt lockout & TTL.
//! - `pc_companion_jobs`: pull-only job queue with CAS FSM and OOB `approval_receipt_sha256`.

use crate::{now_iso, random_hex, StateDb, StoreError};
use chrono::{DateTime, Duration, Utc};
use jeo_bot_policy::{
    can_enqueue_pc_job, can_pc_device_transition, can_pc_job_transition, constant_time_eq,
    is_pair_attempt_allowed, normalize_crockford_pair_code, redact_secrets, sha256_hex,
    PcDeviceState, PcJobState, PcPermissions, MAX_PAIR_ATTEMPTS, MAX_PARTED_DEVICES,
    PAIR_CODE_TTL_SECS,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

pub(crate) fn create_v17_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pc_companion_devices (
            device_id TEXT PRIMARY KEY,
            label TEXT NOT NULL,
            os_kind TEXT NOT NULL,
            token_sha256 TEXT NOT NULL UNIQUE,
            permissions_json TEXT NOT NULL,
            shared_folder_hash TEXT,
            state TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pc_devices_state
            ON pc_companion_devices(state, last_seen_at DESC);

        CREATE TABLE IF NOT EXISTS pc_companion_parted (
            device_id TEXT PRIMARY KEY,
            prev_token_sha256 TEXT NOT NULL,
            parted_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pc_parted_at
            ON pc_companion_parted(parted_at ASC);

        CREATE TABLE IF NOT EXISTS pc_companion_pair_codes (
            code_sha256 TEXT PRIMARY KEY,
            label TEXT NOT NULL,
            attempts INTEGER NOT NULL DEFAULT 0,
            max_attempts INTEGER NOT NULL,
            expires_at TEXT NOT NULL,
            consumed_by_device_id TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pc_pair_codes_exp
            ON pc_companion_pair_codes(expires_at);

        CREATE TABLE IF NOT EXISTS pc_companion_jobs (
            job_id TEXT PRIMARY KEY,
            device_id TEXT NOT NULL REFERENCES pc_companion_devices(device_id) ON DELETE CASCADE,
            subagent_run_id TEXT,
            action_kind TEXT NOT NULL,
            request_json TEXT NOT NULL,
            approval_receipt_sha256 TEXT,
            state TEXT NOT NULL,
            result_json TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pc_jobs_device_state
            ON pc_companion_jobs(device_id, state, created_at ASC);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCompanionDeviceRecord {
    pub device_id: String,
    pub label: String,
    pub os_kind: String,
    pub token_sha256: String,
    pub permissions_json: String,
    pub shared_folder_hash: Option<String>,
    pub state: String,
    pub last_seen_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcPairCodeRecord {
    pub code_sha256: String,
    pub label: String,
    pub attempts: u32,
    pub max_attempts: u32,
    pub expires_at: String,
    pub consumed_by_device_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcPairOutcome {
    pub device: PcCompanionDeviceRecord,
    pub reconnected_from_parted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCompanionJobRecord {
    pub job_id: String,
    pub device_id: String,
    pub subagent_run_id: Option<String>,
    pub action_kind: String,
    pub request_json: String,
    pub approval_receipt_sha256: Option<String>,
    pub state: String,
    pub result_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

fn map_device(row: &rusqlite::Row<'_>) -> rusqlite::Result<PcCompanionDeviceRecord> {
    Ok(PcCompanionDeviceRecord {
        device_id: row.get(0)?,
        label: row.get(1)?,
        os_kind: row.get(2)?,
        token_sha256: row.get(3)?,
        permissions_json: row.get(4)?,
        shared_folder_hash: row.get(5)?,
        state: row.get(6)?,
        last_seen_at: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<PcCompanionJobRecord> {
    Ok(PcCompanionJobRecord {
        job_id: row.get(0)?,
        device_id: row.get(1)?,
        subagent_run_id: row.get(2)?,
        action_kind: row.get(3)?,
        request_json: row.get(4)?,
        approval_receipt_sha256: row.get(5)?,
        state: row.get(6)?,
        result_json: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn scrub_json_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            let red = redact_secrets(s);
            *s = red.text;
        }
        Value::Array(arr) => {
            for item in arr {
                scrub_json_value(item);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                scrub_json_value(item);
            }
        }
        _ => {}
    }
}

fn redact_json_string(raw: &str) -> Result<String, StoreError> {
    let mut val: Value = serde_json::from_str(raw)
        .map_err(|e| StoreError::InvalidArg(format!("invalid_json_payload: {e}")))?;
    scrub_json_value(&mut val);
    serde_json::to_string(&val)
        .map_err(|e| StoreError::InvalidArg(format!("json_encode_error: {e}")))
}

fn is_rfc3339_expired(expires_at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(expires_at)
        .map(|dt| dt.with_timezone(&Utc) <= now)
        .unwrap_or(true)
}

fn cap_parted_devices(conn: &Connection) -> Result<(), StoreError> {
    let count: i64 =
        conn.query_row("SELECT COUNT(*) FROM pc_companion_parted", [], |r| r.get(0))?;
    let excess = count - i64::from(MAX_PARTED_DEVICES);
    if excess > 0 {
        conn.execute(
            "DELETE FROM pc_companion_parted WHERE device_id IN (
                SELECT device_id FROM pc_companion_parted
                ORDER BY parted_at ASC, rowid ASC
                LIMIT ?1
            )",
            params![excess],
        )?;
    }
    Ok(())
}

impl StateDb {
    pub fn mint_pc_pair_code(
        &self,
        label: &str,
        code_plain: &str,
        ttl_secs: u64,
    ) -> Result<PcPairCodeRecord, StoreError> {
        let normalized = normalize_crockford_pair_code(code_plain)
            .ok_or_else(|| StoreError::InvalidArg("invalid_pair_code_format".into()))?;
        let clean_label = redact_secrets(label.trim()).text;
        let clean_label = if clean_label.is_empty() {
            "companion-pc".to_string()
        } else {
            clean_label.chars().take(64).collect()
        };
        let clamped_ttl = ttl_secs.clamp(30, PAIR_CODE_TTL_SECS);
        let now = Utc::now();
        let created_at = now.to_rfc3339();
        let expires_at = (now + Duration::seconds(clamped_ttl as i64)).to_rfc3339();
        let code_sha256 = sha256_hex(normalized.as_bytes());
        self.conn.execute(
            "INSERT INTO pc_companion_pair_codes(
                code_sha256, label, attempts, max_attempts, expires_at, consumed_by_device_id, created_at
             ) VALUES (?1, ?2, 0, ?3, ?4, NULL, ?5)",
            params![code_sha256, clean_label, MAX_PAIR_ATTEMPTS, expires_at, created_at],
        )?;
        Ok(PcPairCodeRecord {
            code_sha256,
            label: clean_label,
            attempts: 0,
            max_attempts: MAX_PAIR_ATTEMPTS,
            expires_at,
            consumed_by_device_id: None,
            created_at,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn consume_pc_pair_code_and_pair_device(
        &self,
        code_plain: &str,
        requested_device_id: Option<&str>,
        prev_token_plain: Option<&str>,
        label: &str,
        os_kind: &str,
        new_token_plain: &str,
        permissions: &PcPermissions,
        shared_folder_hash: Option<&str>,
    ) -> Result<PcPairOutcome, StoreError> {
        if new_token_plain.len() < 16 {
            return Err(StoreError::InvalidArg("device_token_too_short".into()));
        }
        let normalized_code = normalize_crockford_pair_code(code_plain);
        let cand_code_hash = normalized_code.as_deref().map(|c| sha256_hex(c.as_bytes()));
        let new_token_sha256 = sha256_hex(new_token_plain.as_bytes());
        let prev_token_sha256 = prev_token_plain
            .filter(|t| !t.is_empty())
            .map(|t| sha256_hex(t.as_bytes()));
        let permissions_json = serde_json::to_string(permissions)
            .map_err(|e| StoreError::InvalidArg(format!("permissions_encode_error: {e}")))?;
        let clean_label = redact_secrets(label.trim()).text;
        let clean_label: String = if clean_label.is_empty() {
            "companion-pc".to_string()
        } else {
            clean_label.chars().take(64).collect()
        };
        let clean_os = os_kind.trim().to_ascii_lowercase();
        let clean_os = match clean_os.as_str() {
            "macos" | "darwin" => "macos",
            "windows" | "win32" => "windows",
            "linux" => "linux",
            _ => "other",
        };
        let now = Utc::now();
        let now_str = now.to_rfc3339();

        let outcome: Result<PcPairOutcome, StoreError> = self.with_savepoint("sp_pc_pair", |conn| {
            let mut stmt = conn.prepare(
                "SELECT code_sha256, label, attempts, max_attempts, expires_at
                 FROM pc_companion_pair_codes
                 WHERE consumed_by_device_id IS NULL",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, u32>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);

            let mut matched: Option<(String, u32, u32, String)> = None;
            let mut any_active_unlocked = false;
            for (h, _lbl, attempts, max_attempts, expires_at) in &rows {
                let expired = is_rfc3339_expired(expires_at, now);
                if !expired && is_pair_attempt_allowed(*attempts, *max_attempts) {
                    any_active_unlocked = true;
                }
                if let Some(ref cand) = cand_code_hash {
                    if constant_time_eq(h.as_bytes(), cand.as_bytes()) {
                        matched = Some((h.clone(), *attempts, *max_attempts, expires_at.clone()));
                    }
                }
            }

            let Some((code_hash, attempts, max_attempts, expires_at)) = matched else {
                // Commit brute-force attempt increments even though pairing fails.
                let mut hit_lockout = false;
                for (h, _lbl, cur_attempts, max_att, exp) in &rows {
                    if !is_rfc3339_expired(exp, now) {
                        let next = cur_attempts.saturating_add(1);
                        conn.execute(
                            "UPDATE pc_companion_pair_codes SET attempts = ?1 WHERE code_sha256 = ?2",
                            params![next, h],
                        )?;
                        if !is_pair_attempt_allowed(next, *max_att) {
                            hit_lockout = true;
                        }
                    }
                }
                if hit_lockout || (!rows.is_empty() && !any_active_unlocked) {
                    return Ok(Err(StoreError::InvalidArg("pair_code_locked".into())));
                }
                return Ok(Err(StoreError::InvalidArg("pair_code_invalid".into())));
            };

            if !is_pair_attempt_allowed(attempts, max_attempts) {
                return Ok(Err(StoreError::InvalidArg("pair_code_locked".into())));
            }
            if is_rfc3339_expired(&expires_at, now) {
                return Ok(Err(StoreError::InvalidArg("pair_code_expired".into())));
            }

            // Detect parted reconnect memory via device_id and/or previous token hash.
            let mut parted_rows_stmt = conn.prepare(
                "SELECT device_id, prev_token_sha256 FROM pc_companion_parted",
            )?;
            let parted_rows = parted_rows_stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(parted_rows_stmt);

            let mut reconnected_device_id: Option<String> = None;
            for (pid, p_hash) in &parted_rows {
                let id_hit = requested_device_id.is_some_and(|rid| rid == pid);
                let tok_hit = prev_token_sha256
                    .as_deref()
                    .is_some_and(|pt| constant_time_eq(p_hash.as_bytes(), pt.as_bytes()));
                if tok_hit || (id_hit && prev_token_sha256.is_none()) {
                    reconnected_device_id = Some(pid.clone());
                    break;
                }
            }

            let reconnected_from_parted = reconnected_device_id.is_some();
            let device_id = match reconnected_device_id {
                Some(ref pid) => {
                    conn.execute(
                        "DELETE FROM pc_companion_parted WHERE device_id = ?1",
                        params![pid],
                    )?;
                    pid.clone()
                }
                None => requested_device_id
                    .filter(|id| {
                        !id.is_empty()
                            && id.len() <= 64
                            && id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    })
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        format!(
                            "pc_{}",
                            random_hex(8).unwrap_or_else(|_| "0000000000000000".to_string())
                        )
                    }),
            };

            let existing_state: Option<String> = conn
                .query_row(
                    "SELECT state FROM pc_companion_devices WHERE device_id = ?1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(ref st) = existing_state {
                if PcDeviceState::from_str(st).ok() == Some(PcDeviceState::Revoked) {
                    return Ok(Err(StoreError::InvalidArg("device_revoked".into())));
                }
            }

            conn.execute(
                "INSERT INTO pc_companion_devices(
                    device_id, label, os_kind, token_sha256, permissions_json,
                    shared_folder_hash, state, last_seen_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'online', ?7, ?7)
                 ON CONFLICT(device_id) DO UPDATE SET
                    label = excluded.label,
                    os_kind = excluded.os_kind,
                    token_sha256 = excluded.token_sha256,
                    permissions_json = excluded.permissions_json,
                    shared_folder_hash = excluded.shared_folder_hash,
                    state = 'online',
                    last_seen_at = excluded.last_seen_at",
                params![
                    device_id,
                    clean_label,
                    clean_os,
                    new_token_sha256,
                    permissions_json,
                    shared_folder_hash,
                    now_str
                ],
            )?;
            conn.execute(
                "UPDATE pc_companion_pair_codes
                 SET consumed_by_device_id = ?1
                 WHERE code_sha256 = ?2",
                params![device_id, code_hash],
            )?;

            let device = conn.query_row(
                "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                        shared_folder_hash, state, last_seen_at, created_at
                 FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
                map_device,
            )?;
            Ok(Ok(PcPairOutcome {
                device,
                reconnected_from_parted,
            }))
        })?;
        outcome
    }

    pub fn verify_pc_device_token(
        &self,
        bearer_token: &str,
    ) -> Result<Option<PcCompanionDeviceRecord>, StoreError> {
        if bearer_token.is_empty() {
            return Ok(None);
        }
        let cand_hash = sha256_hex(bearer_token.as_bytes());
        let mut stmt = self.conn.prepare(
            "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                    shared_folder_hash, state, last_seen_at, created_at
             FROM pc_companion_devices",
        )?;
        let rows = stmt
            .query_map([], map_device)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut matched = None;
        for row in rows {
            if constant_time_eq(row.token_sha256.as_bytes(), cand_hash.as_bytes())
                && row.state != PcDeviceState::Revoked.as_str()
            {
                matched = Some(row);
            }
        }
        Ok(matched)
    }

    pub fn list_pc_devices(&self) -> Result<Vec<PcCompanionDeviceRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                    shared_folder_hash, state, last_seen_at, created_at
             FROM pc_companion_devices
             ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], map_device)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_pc_device(
        &self,
        device_id: &str,
    ) -> Result<Option<PcCompanionDeviceRecord>, StoreError> {
        let rec = self
            .conn
            .query_row(
                "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                        shared_folder_hash, state, last_seen_at, created_at
                 FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
                map_device,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn list_pc_parted_count(&self) -> Result<usize, StoreError> {
        let c: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM pc_companion_parted", [], |r| r.get(0))?;
        Ok(c as usize)
    }

    pub fn update_pc_device_permissions(
        &self,
        device_id: &str,
        permissions: &PcPermissions,
        shared_folder_hash: Option<&str>,
    ) -> Result<PcCompanionDeviceRecord, StoreError> {
        let permissions_json = serde_json::to_string(permissions)
            .map_err(|e| StoreError::InvalidArg(format!("permissions_encode_error: {e}")))?;
        let changed = self.conn.execute(
            "UPDATE pc_companion_devices
             SET permissions_json = ?1,
                 shared_folder_hash = COALESCE(?2, shared_folder_hash)
             WHERE device_id = ?3 AND state != 'revoked'",
            params![permissions_json, shared_folder_hash, device_id],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidArg("device_not_found_or_revoked".into()));
        }
        self.get_pc_device(device_id)?
            .ok_or_else(|| StoreError::InvalidArg("device_not_found".into()))
    }

    pub fn heartbeat_pc_device(
        &self,
        device_id: &str,
    ) -> Result<PcCompanionDeviceRecord, StoreError> {
        let now_str = now_iso();
        self.with_savepoint("sp_pc_heartbeat", |conn| {
            let cur_state: Option<String> = conn
                .query_row(
                    "SELECT state FROM pc_companion_devices WHERE device_id = ?1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(st_str) = cur_state else {
                return Err(StoreError::InvalidArg("device_not_found".into()));
            };
            let st = PcDeviceState::from_str(&st_str).map_err(StoreError::InvalidArg)?;
            if st == PcDeviceState::Revoked {
                return Err(StoreError::InvalidArg("device_revoked".into()));
            }
            if st != PcDeviceState::Online
                && !can_pc_device_transition(st, PcDeviceState::Online)
            {
                return Err(StoreError::InvalidArg("invalid_device_transition".into()));
            }
            conn.execute(
                "UPDATE pc_companion_devices SET state = 'online', last_seen_at = ?1 WHERE device_id = ?2",
                params![now_str, device_id],
            )?;
            conn.query_row(
                "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                        shared_folder_hash, state, last_seen_at, created_at
                 FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
                map_device,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn leave_pc_device(&self, device_id: &str) -> Result<bool, StoreError> {
        let now_str = now_iso();
        self.with_savepoint("sp_pc_leave", |conn| {
            let prev_hash: Option<String> = conn
                .query_row(
                    "SELECT token_sha256 FROM pc_companion_devices WHERE device_id = ?1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(token_sha) = prev_hash else {
                return Ok(false);
            };
            conn.execute(
                "INSERT INTO pc_companion_parted(device_id, prev_token_sha256, parted_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(device_id) DO UPDATE SET
                    prev_token_sha256 = excluded.prev_token_sha256,
                    parted_at = excluded.parted_at",
                params![device_id, token_sha, now_str],
            )?;
            cap_parted_devices(conn)?;
            conn.execute(
                "DELETE FROM pc_companion_jobs WHERE device_id = ?1",
                params![device_id],
            )?;
            conn.execute(
                "DELETE FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
            )?;
            Ok(true)
        })
    }

    pub fn revoke_pc_device(&self, device_id: &str) -> Result<PcCompanionDeviceRecord, StoreError> {
        let now_str = now_iso();
        self.with_savepoint("sp_pc_revoke", |conn| {
            let cur_state: Option<String> = conn
                .query_row(
                    "SELECT state FROM pc_companion_devices WHERE device_id = ?1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(st_str) = cur_state else {
                return Err(StoreError::InvalidArg("device_not_found".into()));
            };
            let st = PcDeviceState::from_str(&st_str).map_err(StoreError::InvalidArg)?;
            if st != PcDeviceState::Revoked {
                if !can_pc_device_transition(st, PcDeviceState::Revoked) {
                    return Err(StoreError::InvalidArg("invalid_device_transition".into()));
                }
                conn.execute(
                    "UPDATE pc_companion_devices SET state = 'revoked', last_seen_at = ?1 WHERE device_id = ?2",
                    params![now_str, device_id],
                )?;
            }
            conn.execute(
                "UPDATE pc_companion_jobs SET state = 'cancelled', updated_at = ?1
                 WHERE device_id = ?2 AND state IN ('queued', 'leased')",
                params![now_str, device_id],
            )?;
            conn.query_row(
                "SELECT device_id, label, os_kind, token_sha256, permissions_json,
                        shared_folder_hash, state, last_seen_at, created_at
                 FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
                map_device,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn enqueue_pc_job(
        &self,
        device_id: &str,
        subagent_run_id: Option<&str>,
        action_kind: &str,
        request_json: &str,
        approval_receipt_sha256: Option<&str>,
    ) -> Result<PcCompanionJobRecord, StoreError> {
        let clean_action = action_kind.trim().to_ascii_lowercase();
        if clean_action.is_empty()
            || clean_action.len() > 64
            || !clean_action
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(StoreError::InvalidArg("invalid_action_kind".into()));
        }
        let clean_req = redact_json_string(request_json)?;
        let now_str = now_iso();
        let job_id = format!("pcjob_{}", random_hex(8)?);
        self.with_savepoint("sp_pc_job_enq", |conn| {
            let st_str: Option<String> = conn
                .query_row(
                    "SELECT state FROM pc_companion_devices WHERE device_id = ?1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(st_str) = st_str else {
                return Err(StoreError::InvalidArg("device_not_found".into()));
            };
            if PcDeviceState::from_str(&st_str).ok() == Some(PcDeviceState::Revoked) {
                return Err(StoreError::InvalidArg("device_revoked".into()));
            }
            let pending: u32 = conn.query_row(
                "SELECT COUNT(*) FROM pc_companion_jobs
                 WHERE device_id = ?1 AND state IN ('queued', 'leased')",
                params![device_id],
                |r| r.get(0),
            )?;
            if !can_enqueue_pc_job(pending) {
                return Err(StoreError::InvalidArg("device_job_queue_full".into()));
            }
            conn.execute(
                "INSERT INTO pc_companion_jobs(
                    job_id, device_id, subagent_run_id, action_kind, request_json,
                    approval_receipt_sha256, state, result_json, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', NULL, ?7, ?7)",
                params![
                    job_id,
                    device_id,
                    subagent_run_id,
                    clean_action,
                    clean_req,
                    approval_receipt_sha256,
                    now_str
                ],
            )?;
            conn.query_row(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs WHERE job_id = ?1",
                params![job_id],
                map_job,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn lease_next_pc_job(
        &self,
        device_id: &str,
    ) -> Result<Option<PcCompanionJobRecord>, StoreError> {
        let now_str = now_iso();
        self.with_savepoint("sp_pc_job_lease", |conn| {
            let candidate_id: Option<String> = conn
                .query_row(
                    "SELECT job_id FROM pc_companion_jobs
                     WHERE device_id = ?1 AND state = 'queued'
                     ORDER BY created_at ASC, rowid ASC
                     LIMIT 1",
                    params![device_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(job_id) = candidate_id else {
                return Ok(None);
            };
            let changed = conn.execute(
                "UPDATE pc_companion_jobs SET state = 'leased', updated_at = ?1
                 WHERE job_id = ?2 AND device_id = ?3 AND state = 'queued'",
                params![now_str, job_id, device_id],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            let job = conn.query_row(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs WHERE job_id = ?1",
                params![job_id],
                map_job,
            )?;
            Ok(Some(job))
        })
    }

    pub fn complete_pc_job(
        &self,
        device_id: &str,
        job_id: &str,
        target_state: PcJobState,
        result_json: &str,
        supplied_receipt_sha256: Option<&str>,
    ) -> Result<PcCompanionJobRecord, StoreError> {
        let clean_result = redact_json_string(result_json)?;
        let now_str = now_iso();
        self.with_savepoint("sp_pc_job_complete", |conn| {
            let job: Option<PcCompanionJobRecord> = conn
                .query_row(
                    "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                            approval_receipt_sha256, state, result_json, created_at, updated_at
                     FROM pc_companion_jobs WHERE job_id = ?1",
                    params![job_id],
                    map_job,
                )
                .optional()?;
            let Some(job) = job else {
                return Err(StoreError::InvalidArg("job_not_found".into()));
            };
            if job.device_id != device_id {
                return Err(StoreError::InvalidArg("job_device_mismatch".into()));
            }
            let cur_state = PcJobState::from_str(&job.state).map_err(StoreError::InvalidArg)?;
            if !can_pc_job_transition(cur_state, target_state) {
                return Err(StoreError::InvalidArg("invalid_job_transition".into()));
            }
            let perms_json: String = conn.query_row(
                "SELECT permissions_json FROM pc_companion_devices WHERE device_id = ?1",
                params![device_id],
                |r| r.get(0),
            )?;
            let perms = PcPermissions::from_strict_json(&perms_json)
                .map_err(|_| StoreError::InvalidArg("invalid_stored_permissions".into()))?;
            if target_state == PcJobState::Done
                && perms.requires_oob_receipt_for_action(&job.action_kind)
            {
                let Some(expected) = job.approval_receipt_sha256.as_deref() else {
                    return Err(StoreError::InvalidArg(
                        "oob_approval_receipt_missing".into(),
                    ));
                };
                let Some(got) = supplied_receipt_sha256 else {
                    return Err(StoreError::InvalidArg(
                        "oob_approval_receipt_missing".into(),
                    ));
                };
                if expected.is_empty()
                    || got.is_empty()
                    || !constant_time_eq(expected.as_bytes(), got.as_bytes())
                {
                    return Err(StoreError::InvalidArg(
                        "oob_approval_receipt_mismatch".into(),
                    ));
                }
            }
            let changed = conn.execute(
                "UPDATE pc_companion_jobs
                 SET state = ?1, result_json = ?2, updated_at = ?3
                 WHERE job_id = ?4 AND device_id = ?5 AND state = ?6",
                params![
                    target_state.as_str(),
                    clean_result,
                    now_str,
                    job_id,
                    device_id,
                    cur_state.as_str()
                ],
            )?;
            if changed == 0 {
                return Err(StoreError::InvalidArg("job_cas_conflict".into()));
            }
            conn.query_row(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs WHERE job_id = ?1",
                params![job_id],
                map_job,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn list_pc_jobs(
        &self,
        device_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<PcCompanionJobRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        if let Some(dev) = device_id {
            let mut stmt = self.conn.prepare(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs
                 WHERE device_id = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![dev, cap], map_job)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![cap], map_job)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    }

    pub fn get_pc_job(&self, job_id: &str) -> Result<Option<PcCompanionJobRecord>, StoreError> {
        let rec = self
            .conn
            .query_row(
                "SELECT job_id, device_id, subagent_run_id, action_kind, request_json,
                        approval_receipt_sha256, state, result_json, created_at, updated_at
                 FROM pc_companion_jobs WHERE job_id = ?1",
                params![job_id],
                map_job,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn forget_pc_companion_data_matching(&self, needle: &str) -> Result<usize, StoreError> {
        let q = needle.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Ok(0);
        }
        let like = format!("%{q}%");
        let n_jobs = self.conn.execute(
            "DELETE FROM pc_companion_jobs
             WHERE lower(request_json) LIKE ?1 OR lower(COALESCE(result_json, '')) LIKE ?1",
            params![like],
        )?;
        Ok(n_jobs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;
    use jeo_bot_policy::{ApprovalChannel, BrowserPermission};

    #[test]
    fn lossless_v16_and_v14_to_v17_migrations_preserve_rows() {
        for from_ver in [14i64, 16i64] {
            let dir = std::env::temp_dir()
                .join(format!("jeobts-v{from_ver}-v17-{}", random_hex(6).unwrap()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("state.db");
            {
                let db = StateDb::open(&path).unwrap();
                db.conn
                    .execute(
                        "INSERT INTO agent_runs(id, bot_slug, state, intent_json, started_at, updated_at)
                         VALUES ('run_keep_v17', 'alpha', 'completed', '{\"cap\":\"direct_reply\"}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                        [],
                    )
                    .unwrap();
                if from_ver == 14 {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS pc_companion_jobs;
                             DROP TABLE IF EXISTS pc_companion_pair_codes;
                             DROP TABLE IF EXISTS pc_companion_parted;
                             DROP TABLE IF EXISTS pc_companion_devices;
                             DROP TABLE IF EXISTS verified_skill_replay_runs;
                             DROP TABLE IF EXISTS verified_skill_contracts;
                             DROP TABLE IF EXISTS subagent_ephemeral_traces;
                             DROP TABLE IF EXISTS subagent_runs;
                             PRAGMA user_version = 14;",
                        )
                        .unwrap();
                } else {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS pc_companion_jobs;
                             DROP TABLE IF EXISTS pc_companion_pair_codes;
                             DROP TABLE IF EXISTS pc_companion_parted;
                             DROP TABLE IF EXISTS pc_companion_devices;
                             PRAGMA user_version = 16;",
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
            let kept: i64 = reopened
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM agent_runs WHERE id = 'run_keep_v17'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(kept, 1);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn pair_lockout_parted_cap_reconnect_cas_jobs_and_oob_receipt() {
        let dir = std::env::temp_dir().join(format!("jeobts-pc-v17-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = StateDb::open(&dir.join("state.db")).unwrap();

        // 5-attempt lockout test.
        db.mint_pc_pair_code("desk", "ABCD2345", 600).unwrap();
        for i in 0..5 {
            let err = db
                .consume_pc_pair_code_and_pair_device(
                    &format!("ZZZZ000{i}"),
                    None,
                    None,
                    "desk",
                    "macos",
                    "tok_0123456789abcdef",
                    &PcPermissions::safe_default(),
                    None,
                )
                .unwrap_err();
            if i < 4 {
                assert!(err.to_string().contains("pair_code_invalid"));
            } else {
                assert!(err.to_string().contains("pair_code_locked"));
            }
        }
        let locked = db
            .consume_pc_pair_code_and_pair_device(
                "ABCD2345",
                None,
                None,
                "desk",
                "macos",
                "tok_0123456789abcdef",
                &PcPermissions::safe_default(),
                None,
            )
            .unwrap_err();
        assert!(locked.to_string().contains("pair_code_locked"));

        // Fresh pair, leave, parted reconnect memory.
        db.mint_pc_pair_code("laptop", "WXYZ6789", 600).unwrap();
        let perms = PcPermissions {
            browser: BrowserPermission::AskBeforeAct,
            share_folder: true,
            show_status: true,
            approval_channel: ApprovalChannel::BothHereAndServer,
            autostart: false,
        };
        let p1 = db
            .consume_pc_pair_code_and_pair_device(
                "WXYZ6789",
                Some("dev_alpha"),
                None,
                "laptop",
                "macos",
                "tok_first_0123456789",
                &perms,
                Some("folderhash1"),
            )
            .unwrap();
        assert!(!p1.reconnected_from_parted);
        assert!(db
            .verify_pc_device_token("tok_first_0123456789")
            .unwrap()
            .is_some());
        assert!(db.leave_pc_device("dev_alpha").unwrap());
        assert!(db
            .verify_pc_device_token("tok_first_0123456789")
            .unwrap()
            .is_none());

        db.mint_pc_pair_code("laptop", "MNPQ2345", 600).unwrap();
        let p2 = db
            .consume_pc_pair_code_and_pair_device(
                "MNPQ2345",
                Some("dev_alpha"),
                Some("tok_first_0123456789"),
                "laptop",
                "macos",
                "tok_second_012345678",
                &perms,
                Some("folderhash1"),
            )
            .unwrap();
        assert!(p2.reconnected_from_parted);
        assert_eq!(p2.device.device_id, "dev_alpha");

        // Cap parted devices at MAX_PARTED_DEVICES (200).
        for idx in 0..205u32 {
            let dev_id = format!("cap_{idx:03}");
            db.mint_pc_pair_code("cap", &format!("2{:07}", idx), 600)
                .unwrap();
            db.consume_pc_pair_code_and_pair_device(
                &format!("2{:07}", idx),
                Some(&dev_id),
                None,
                "cap",
                "windows",
                &format!("tok_cap_{idx:012}"),
                &PcPermissions::safe_default(),
                None,
            )
            .unwrap();
            db.leave_pc_device(&dev_id).unwrap();
        }
        assert_eq!(
            db.list_pc_parted_count().unwrap(),
            MAX_PARTED_DEVICES as usize
        );

        // Enqueue, lease, cross-device IDOR check, OOB receipt check.
        let receipt = sha256_hex(b"approved-by-owner-oob");
        let priv_job = db
            .enqueue_pc_job(
                "dev_alpha",
                None,
                "browser_act",
                r#"{"url":"https://example.com"}"#,
                Some(&receipt),
            )
            .unwrap();
        let leased = db.lease_next_pc_job("dev_alpha").unwrap().unwrap();
        assert_eq!(leased.job_id, priv_job.job_id);
        assert_eq!(leased.state, "leased");
        assert!(db
            .complete_pc_job(
                "other_dev",
                &priv_job.job_id,
                PcJobState::Done,
                "{}",
                Some(&receipt)
            )
            .is_err());
        assert!(db
            .complete_pc_job("dev_alpha", &priv_job.job_id, PcJobState::Done, "{}", None)
            .is_err());
        assert!(db
            .complete_pc_job(
                "dev_alpha",
                &priv_job.job_id,
                PcJobState::Done,
                "{}",
                Some("wrong_receipt")
            )
            .is_err());
        let done = db
            .complete_pc_job(
                "dev_alpha",
                &priv_job.job_id,
                PcJobState::Done,
                r#"{"ok":true,"note":"canary_secret_fact"}"#,
                Some(&receipt),
            )
            .unwrap();
        assert_eq!(done.state, "done");
        assert_eq!(
            db.forget_pc_companion_data_matching("canary_secret_fact")
                .unwrap(),
            1
        );
        assert!(db.get_pc_job(&priv_job.job_id).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
