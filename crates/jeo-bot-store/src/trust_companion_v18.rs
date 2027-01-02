//! Additive `state.db` v18 schema for Phase S4-D:
//! - `trust_profiles`: `(bot_slug, action_class, target_scope)` progressive trust ladder (`L0–L3`).
//! - `trust_action_receipts`: delta preview + execution receipts supporting 1-click Undo.
//! - `companion_preferences`: strictly `private_only` owner tone/callsign/briefing settings.

use crate::{now_iso, random_hex, StateDb, StoreError};
use jeo_bot_policy::{
    demote_trust_level_on_incident, evaluate_trust_decision, is_hard_gate_action_class,
    next_trust_level_after_clean_approval, normalize_trust_scope, redact_secrets,
    ApprovalSteeringChoice, BlastRadius, CompanionPreferencesInput, ToneStyle, TrustEvaluation,
    TrustLevel,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

pub(crate) fn create_v18_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS trust_profiles (
            bot_slug TEXT NOT NULL,
            action_class TEXT NOT NULL,
            target_scope TEXT NOT NULL,
            trust_level INTEGER NOT NULL DEFAULT 0,
            consecutive_clean_approvals INTEGER NOT NULL DEFAULT 0,
            undo_or_reject_count INTEGER NOT NULL DEFAULT 0,
            last_transition_reason TEXT,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (bot_slug, action_class, target_scope)
        );

        CREATE TABLE IF NOT EXISTS trust_action_receipts (
            receipt_id TEXT PRIMARY KEY,
            bot_slug TEXT NOT NULL,
            action_class TEXT NOT NULL,
            target_scope TEXT NOT NULL,
            intent_summary TEXT NOT NULL,
            rationale TEXT NOT NULL,
            blast_radius TEXT NOT NULL,
            reversible INTEGER NOT NULL DEFAULT 1,
            trust_level_at_exec INTEGER NOT NULL DEFAULT 0,
            execution_mode TEXT NOT NULL,
            delta_preview_json TEXT NOT NULL,
            steering_choice TEXT NOT NULL,
            undone_at TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_trust_receipts_bot_created
            ON trust_action_receipts(bot_slug, created_at DESC);

        CREATE TABLE IF NOT EXISTS companion_preferences (
            owner_key TEXT PRIMARY KEY DEFAULT 'owner',
            display_callsign TEXT,
            tone_style TEXT NOT NULL DEFAULT 'warm_ko_haeyo',
            quiet_hours_json TEXT NOT NULL DEFAULT '{}',
            briefing_cadence_json TEXT NOT NULL DEFAULT '{}',
            mascot_proactive_tips INTEGER NOT NULL DEFAULT 1,
            sensitivity TEXT NOT NULL DEFAULT 'private_only',
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustProfileRecord {
    pub bot_slug: String,
    pub action_class: String,
    pub target_scope: String,
    pub trust_level: u8,
    pub trust_level_name: String,
    pub consecutive_clean_approvals: u32,
    pub undo_or_reject_count: u32,
    pub hard_gate_locked: bool,
    pub last_transition_reason: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustActionReceiptRecord {
    pub receipt_id: String,
    pub bot_slug: String,
    pub action_class: String,
    pub target_scope: String,
    pub intent_summary: String,
    pub rationale: String,
    pub blast_radius: String,
    pub reversible: bool,
    pub trust_level_at_exec: u8,
    pub execution_mode: String,
    pub delta_preview_json: String,
    pub steering_choice: String,
    pub undone_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionPreferencesRecord {
    pub owner_key: String,
    pub display_callsign: Option<String>,
    pub tone_style: String,
    pub quiet_hours_json: String,
    pub briefing_cadence_json: String,
    pub mascot_proactive_tips: bool,
    pub sensitivity: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct RecordTrustApprovalInput {
    pub bot_slug: String,
    pub action_class: String,
    pub target_scope: String,
    pub intent_summary: String,
    pub rationale: String,
    pub reversible: bool,
    pub explicit_blast: Option<BlastRadius>,
    pub delta_preview_json: String,
    pub steering_choice: ApprovalSteeringChoice,
    pub incident_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustApprovalOutcome {
    pub profile: TrustProfileRecord,
    pub receipt: TrustActionReceiptRecord,
    pub evaluation: TrustEvaluation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustUndoOutcome {
    pub receipt: TrustActionReceiptRecord,
    pub profile: TrustProfileRecord,
}

fn map_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrustProfileRecord> {
    let action_class: String = row.get(1)?;
    let raw_level: u8 = row.get(3)?;
    let hard_gated = is_hard_gate_action_class(&action_class)
        || TrustLevel::from_u8(raw_level) == TrustLevel::L3HardGate;
    let level = if hard_gated {
        TrustLevel::L3HardGate
    } else {
        TrustLevel::from_u8(raw_level)
    };
    Ok(TrustProfileRecord {
        bot_slug: row.get(0)?,
        action_class,
        target_scope: row.get(2)?,
        trust_level: level.as_u8(),
        trust_level_name: level.as_str().to_string(),
        consecutive_clean_approvals: row.get(4)?,
        undo_or_reject_count: row.get(5)?,
        hard_gate_locked: hard_gated,
        last_transition_reason: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn map_receipt(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrustActionReceiptRecord> {
    Ok(TrustActionReceiptRecord {
        receipt_id: row.get(0)?,
        bot_slug: row.get(1)?,
        action_class: row.get(2)?,
        target_scope: row.get(3)?,
        intent_summary: row.get(4)?,
        rationale: row.get(5)?,
        blast_radius: row.get(6)?,
        reversible: row.get::<_, i64>(7)? != 0,
        trust_level_at_exec: row.get(8)?,
        execution_mode: row.get(9)?,
        delta_preview_json: row.get(10)?,
        steering_choice: row.get(11)?,
        undone_at: row.get(12)?,
        created_at: row.get(13)?,
    })
}

fn scrub_json_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            *s = redact_secrets(s).text;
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

fn scrub_delta_preview_json(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "{}".to_string();
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(mut val) => {
            scrub_json_value(&mut val);
            serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string())
        }
        Err(_) => serde_json::json!({ "summary": redact_secrets(trimmed).text }).to_string(),
    }
}

fn clean_action_class(raw: &str) -> Result<String, StoreError> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || s.len() > 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(StoreError::InvalidArg("invalid_action_class".into()));
    }
    Ok(s)
}

fn clean_bot_slug_field(raw: &str) -> Result<String, StoreError> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 64 || s.chars().any(|c| c.is_control()) {
        return Err(StoreError::InvalidArg("invalid_bot_slug".into()));
    }
    Ok(s.to_string())
}

fn default_companion_preferences() -> CompanionPreferencesRecord {
    CompanionPreferencesRecord {
        owner_key: "owner".to_string(),
        display_callsign: None,
        tone_style: ToneStyle::WarmKoHaeyo.as_str().to_string(),
        quiet_hours_json: "{}".to_string(),
        briefing_cadence_json: "{}".to_string(),
        mascot_proactive_tips: true,
        sensitivity: "private_only".to_string(),
        updated_at: now_iso(),
    }
}

impl StateDb {
    pub fn list_trust_profiles(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<TrustProfileRecord>, StoreError> {
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, action_class, target_scope, trust_level,
                        consecutive_clean_approvals, undo_or_reject_count,
                        last_transition_reason, updated_at
                 FROM trust_profiles
                 WHERE bot_slug = ?1
                 ORDER BY updated_at DESC, action_class ASC",
            )?;
            let rows = stmt
                .query_map(params![slug], map_profile)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, action_class, target_scope, trust_level,
                        consecutive_clean_approvals, undo_or_reject_count,
                        last_transition_reason, updated_at
                 FROM trust_profiles
                 ORDER BY updated_at DESC, bot_slug ASC, action_class ASC",
            )?;
            let rows = stmt
                .query_map([], map_profile)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    }

    pub fn get_trust_profile(
        &self,
        bot_slug: &str,
        action_class: &str,
        target_scope: &str,
    ) -> Result<Option<TrustProfileRecord>, StoreError> {
        let action = clean_action_class(action_class)?;
        let scope = normalize_trust_scope(target_scope).map_err(StoreError::InvalidArg)?;
        let rec = self
            .conn
            .query_row(
                "SELECT bot_slug, action_class, target_scope, trust_level,
                        consecutive_clean_approvals, undo_or_reject_count,
                        last_transition_reason, updated_at
                 FROM trust_profiles
                 WHERE bot_slug = ?1 AND action_class = ?2 AND target_scope = ?3",
                params![bot_slug.trim(), action, scope],
                map_profile,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn evaluate_trust_action(
        &self,
        bot_slug: &str,
        action_class: &str,
        target_scope: &str,
        reversible: bool,
        explicit_blast: Option<BlastRadius>,
    ) -> Result<(TrustEvaluation, Option<TrustProfileRecord>), StoreError> {
        let slug = clean_bot_slug_field(bot_slug)?;
        let action = clean_action_class(action_class)?;
        let scope = normalize_trust_scope(target_scope).map_err(StoreError::InvalidArg)?;
        let profile = self.get_trust_profile(&slug, &action, &scope)?;
        let (level, clean, _undos) = match &profile {
            Some(p) => (
                TrustLevel::from_u8(p.trust_level),
                p.consecutive_clean_approvals,
                p.undo_or_reject_count,
            ),
            None => (TrustLevel::L0PreviewOnly, 0, 0),
        };
        let eval =
            evaluate_trust_decision(&action, &scope, level, clean, 0, reversible, explicit_blast);
        Ok((eval, profile))
    }

    pub fn record_trust_approval_and_receipt(
        &self,
        input: &RecordTrustApprovalInput,
    ) -> Result<TrustApprovalOutcome, StoreError> {
        let slug = clean_bot_slug_field(&input.bot_slug)?;
        let action = clean_action_class(&input.action_class)?;
        let scope = normalize_trust_scope(&input.target_scope).map_err(StoreError::InvalidArg)?;
        let hard_gated = is_hard_gate_action_class(&action);
        let eff_reversible = if hard_gated { false } else { input.reversible };
        let clean_intent: String = redact_secrets(input.intent_summary.trim())
            .text
            .chars()
            .take(240)
            .collect();
        let clean_rationale: String = redact_secrets(input.rationale.trim())
            .text
            .chars()
            .take(360)
            .collect();
        let clean_delta = scrub_delta_preview_json(&input.delta_preview_json);
        let now_str = now_iso();
        let receipt_id = format!("trcp_{}", random_hex(8)?);

        self.with_savepoint("sp_trust_rec", |conn| {
            let existing: Option<(u8, u32, u32)> = conn
                .query_row(
                    "SELECT trust_level, consecutive_clean_approvals, undo_or_reject_count
                     FROM trust_profiles
                     WHERE bot_slug = ?1 AND action_class = ?2 AND target_scope = ?3",
                    params![slug, action, scope],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            let (cur_level, cur_clean, cur_undos) = match existing {
                Some((lvl, cl, un)) => (TrustLevel::from_u8(lvl), cl, un),
                None => (
                    if hard_gated {
                        TrustLevel::L3HardGate
                    } else {
                        TrustLevel::L0PreviewOnly
                    },
                    0,
                    0,
                ),
            };

            let eval_at_exec = evaluate_trust_decision(
                &action,
                &scope,
                cur_level,
                cur_clean,
                0,
                eff_reversible,
                input.explicit_blast,
            );

            let (next_level, next_clean, next_undos, reason) = if let Some(ref inc) =
                input.incident_reason
            {
                let dem = demote_trust_level_on_incident(cur_level, hard_gated);
                (
                    dem,
                    0,
                    cur_undos.saturating_add(1),
                    format!("incident_demotion:{}", redact_secrets(inc).text),
                )
            } else {
                match input.steering_choice {
                    ApprovalSteeringChoice::Cancel => {
                        let dem = demote_trust_level_on_incident(cur_level, hard_gated);
                        (
                            dem,
                            0,
                            cur_undos.saturating_add(1),
                            "owner_cancelled_demotion".to_string(),
                        )
                    }
                    ApprovalSteeringChoice::NarrowScope | ApprovalSteeringChoice::DryRunOnly => {
                        let stay = if hard_gated {
                            TrustLevel::L3HardGate
                        } else {
                            cur_level
                        };
                        (
                            stay,
                            cur_clean,
                            cur_undos,
                            format!("steering_{}", input.steering_choice.as_str()),
                        )
                    }
                    ApprovalSteeringChoice::ProceedAsRequested => {
                        let inc_clean = cur_clean.saturating_add(1);
                        let promoted = next_trust_level_after_clean_approval(
                            cur_level,
                            eff_reversible,
                            hard_gated,
                            inc_clean,
                            0,
                        );
                        let rsn = if hard_gated {
                            "hard_gate_locked".to_string()
                        } else if promoted != cur_level {
                            format!("promoted_to_{}", promoted.as_str())
                        } else {
                            "clean_approval".to_string()
                        };
                        (promoted, inc_clean, cur_undos, rsn)
                    }
                }
            };

            conn.execute(
                "INSERT INTO trust_profiles(
                    bot_slug, action_class, target_scope, trust_level,
                    consecutive_clean_approvals, undo_or_reject_count,
                    last_transition_reason, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(bot_slug, action_class, target_scope) DO UPDATE SET
                    trust_level = excluded.trust_level,
                    consecutive_clean_approvals = excluded.consecutive_clean_approvals,
                    undo_or_reject_count = excluded.undo_or_reject_count,
                    last_transition_reason = excluded.last_transition_reason,
                    updated_at = excluded.updated_at",
                params![
                    slug,
                    action,
                    scope,
                    next_level.as_u8(),
                    next_clean,
                    next_undos,
                    reason,
                    now_str
                ],
            )?;

            conn.execute(
                "INSERT INTO trust_action_receipts(
                    receipt_id, bot_slug, action_class, target_scope,
                    intent_summary, rationale, blast_radius, reversible,
                    trust_level_at_exec, execution_mode, delta_preview_json,
                    steering_choice, undone_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, ?13)",
                params![
                    receipt_id,
                    slug,
                    action,
                    scope,
                    clean_intent,
                    clean_rationale,
                    eval_at_exec.blast_radius.as_str(),
                    if eff_reversible { 1i64 } else { 0i64 },
                    eval_at_exec.effective_level.as_u8(),
                    eval_at_exec.execution_mode.as_str(),
                    clean_delta,
                    input.steering_choice.as_str(),
                    now_str
                ],
            )?;

            let profile = conn.query_row(
                "SELECT bot_slug, action_class, target_scope, trust_level,
                        consecutive_clean_approvals, undo_or_reject_count,
                        last_transition_reason, updated_at
                 FROM trust_profiles
                 WHERE bot_slug = ?1 AND action_class = ?2 AND target_scope = ?3",
                params![slug, action, scope],
                map_profile,
            )?;
            let receipt = conn.query_row(
                "SELECT receipt_id, bot_slug, action_class, target_scope,
                        intent_summary, rationale, blast_radius, reversible,
                        trust_level_at_exec, execution_mode, delta_preview_json,
                        steering_choice, undone_at, created_at
                 FROM trust_action_receipts WHERE receipt_id = ?1",
                params![receipt_id],
                map_receipt,
            )?;
            let evaluation = evaluate_trust_decision(
                &action,
                &scope,
                next_level,
                next_clean,
                0,
                eff_reversible,
                input.explicit_blast,
            );
            Ok(TrustApprovalOutcome {
                profile,
                receipt,
                evaluation,
            })
        })
    }

    pub fn undo_trust_receipt(&self, receipt_id: &str) -> Result<TrustUndoOutcome, StoreError> {
        let now_str = now_iso();
        self.with_savepoint("sp_trust_undo", |conn| {
            let rec: Option<TrustActionReceiptRecord> = conn
                .query_row(
                    "SELECT receipt_id, bot_slug, action_class, target_scope,
                            intent_summary, rationale, blast_radius, reversible,
                            trust_level_at_exec, execution_mode, delta_preview_json,
                            steering_choice, undone_at, created_at
                     FROM trust_action_receipts WHERE receipt_id = ?1",
                    params![receipt_id],
                    map_receipt,
                )
                .optional()?;
            let Some(rec) = rec else {
                return Err(StoreError::InvalidArg("trust_receipt_not_found".into()));
            };
            if rec.undone_at.is_some() {
                return Err(StoreError::InvalidArg("trust_receipt_already_undone".into()));
            }
            if !rec.reversible || is_hard_gate_action_class(&rec.action_class) {
                return Err(StoreError::InvalidArg("trust_receipt_not_reversible".into()));
            }

            conn.execute(
                "UPDATE trust_action_receipts SET undone_at = ?1 WHERE receipt_id = ?2 AND undone_at IS NULL",
                params![now_str, receipt_id],
            )?;

            let cur_level: u8 = conn
                .query_row(
                    "SELECT trust_level FROM trust_profiles
                     WHERE bot_slug = ?1 AND action_class = ?2 AND target_scope = ?3",
                    params![rec.bot_slug, rec.action_class, rec.target_scope],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let hard_gated = is_hard_gate_action_class(&rec.action_class);
            let demoted = demote_trust_level_on_incident(TrustLevel::from_u8(cur_level), hard_gated);
            conn.execute(
                "INSERT INTO trust_profiles(
                    bot_slug, action_class, target_scope, trust_level,
                    consecutive_clean_approvals, undo_or_reject_count,
                    last_transition_reason, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, 0, 1, 'undo_demotion_to_l0', ?5)
                 ON CONFLICT(bot_slug, action_class, target_scope) DO UPDATE SET
                    trust_level = excluded.trust_level,
                    consecutive_clean_approvals = 0,
                    undo_or_reject_count = trust_profiles.undo_or_reject_count + 1,
                    last_transition_reason = excluded.last_transition_reason,
                    updated_at = excluded.updated_at",
                params![rec.bot_slug, rec.action_class, rec.target_scope, demoted.as_u8(), now_str],
            )?;

            let receipt = conn.query_row(
                "SELECT receipt_id, bot_slug, action_class, target_scope,
                        intent_summary, rationale, blast_radius, reversible,
                        trust_level_at_exec, execution_mode, delta_preview_json,
                        steering_choice, undone_at, created_at
                 FROM trust_action_receipts WHERE receipt_id = ?1",
                params![receipt_id],
                map_receipt,
            )?;
            let profile = conn.query_row(
                "SELECT bot_slug, action_class, target_scope, trust_level,
                        consecutive_clean_approvals, undo_or_reject_count,
                        last_transition_reason, updated_at
                 FROM trust_profiles
                 WHERE bot_slug = ?1 AND action_class = ?2 AND target_scope = ?3",
                params![rec.bot_slug, rec.action_class, rec.target_scope],
                map_profile,
            )?;
            Ok(TrustUndoOutcome { receipt, profile })
        })
    }

    pub fn list_trust_receipts(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<TrustActionReceiptRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT receipt_id, bot_slug, action_class, target_scope,
                        intent_summary, rationale, blast_radius, reversible,
                        trust_level_at_exec, execution_mode, delta_preview_json,
                        steering_choice, undone_at, created_at
                 FROM trust_action_receipts
                 WHERE bot_slug = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![slug, cap], map_receipt)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT receipt_id, bot_slug, action_class, target_scope,
                        intent_summary, rationale, blast_radius, reversible,
                        trust_level_at_exec, execution_mode, delta_preview_json,
                        steering_choice, undone_at, created_at
                 FROM trust_action_receipts
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![cap], map_receipt)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    }

    pub fn get_companion_preferences(&self) -> Result<CompanionPreferencesRecord, StoreError> {
        let rec = self
            .conn
            .query_row(
                "SELECT owner_key, display_callsign, tone_style, quiet_hours_json,
                        briefing_cadence_json, mascot_proactive_tips, sensitivity, updated_at
                 FROM companion_preferences WHERE owner_key = 'owner'",
                [],
                |r| {
                    let tone_raw: String = r.get(2)?;
                    let tone = ToneStyle::from_str(&tone_raw).unwrap_or(ToneStyle::WarmKoHaeyo);
                    Ok(CompanionPreferencesRecord {
                        owner_key: r.get(0)?,
                        display_callsign: r.get(1)?,
                        tone_style: tone.as_str().to_string(),
                        quiet_hours_json: r.get(3)?,
                        briefing_cadence_json: r.get(4)?,
                        mascot_proactive_tips: r.get::<_, i64>(5)? != 0,
                        // Always project as private_only defensively.
                        sensitivity: "private_only".to_string(),
                        updated_at: r.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(rec.unwrap_or_else(default_companion_preferences))
    }

    pub fn upsert_companion_preferences(
        &self,
        input: &CompanionPreferencesInput,
    ) -> Result<CompanionPreferencesRecord, StoreError> {
        let clean = input
            .validate_and_sanitize()
            .map_err(StoreError::InvalidArg)?;
        let now_str = now_iso();
        self.conn.execute(
            "INSERT INTO companion_preferences(
                owner_key, display_callsign, tone_style, quiet_hours_json,
                briefing_cadence_json, mascot_proactive_tips, sensitivity, updated_at
             ) VALUES ('owner', ?1, ?2, ?3, ?4, ?5, 'private_only', ?6)
             ON CONFLICT(owner_key) DO UPDATE SET
                display_callsign = excluded.display_callsign,
                tone_style = excluded.tone_style,
                quiet_hours_json = excluded.quiet_hours_json,
                briefing_cadence_json = excluded.briefing_cadence_json,
                mascot_proactive_tips = excluded.mascot_proactive_tips,
                sensitivity = 'private_only',
                updated_at = excluded.updated_at",
            params![
                clean.display_callsign,
                clean.tone_style.as_str(),
                clean.quiet_hours_json,
                clean.briefing_cadence_json,
                if clean.mascot_proactive_tips {
                    1i64
                } else {
                    0i64
                },
                now_str
            ],
        )?;
        self.get_companion_preferences()
    }

    pub fn reset_companion_preferences(&self) -> Result<CompanionPreferencesRecord, StoreError> {
        self.conn.execute(
            "DELETE FROM companion_preferences WHERE owner_key = 'owner'",
            [],
        )?;
        Ok(default_companion_preferences())
    }

    pub fn forget_trust_and_companion_matching(&self, needle: &str) -> Result<usize, StoreError> {
        let q = needle.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Ok(0);
        }
        let like = format!("%{q}%");
        let n_rcp = self.conn.execute(
            "DELETE FROM trust_action_receipts
             WHERE lower(intent_summary) LIKE ?1
                OR lower(rationale) LIKE ?1
                OR lower(delta_preview_json) LIKE ?1",
            params![like],
        )?;
        let n_pref = self.conn.execute(
            "UPDATE companion_preferences
             SET display_callsign = NULL, updated_at = ?2
             WHERE lower(COALESCE(display_callsign, '')) LIKE ?1",
            params![like, now_iso()],
        )?;
        Ok(n_rcp + n_pref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;

    #[test]
    fn lossless_v17_and_v14_to_v18_migrations_preserve_rows() {
        for from_ver in [14i64, 17i64] {
            let dir = std::env::temp_dir()
                .join(format!("jeobts-v{from_ver}-v18-{}", random_hex(6).unwrap()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("state.db");
            {
                let db = StateDb::open(&path).unwrap();
                db.conn
                    .execute(
                        "INSERT INTO agent_runs(id, bot_slug, state, intent_json, started_at, updated_at)
                         VALUES ('run_keep_v18', 'alpha', 'completed', '{\"cap\":\"direct_reply\"}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                        [],
                    )
                    .unwrap();
                if from_ver == 14 {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS companion_preferences;
                             DROP TABLE IF EXISTS trust_action_receipts;
                             DROP TABLE IF EXISTS trust_profiles;
                             DROP TABLE IF EXISTS pc_companion_jobs;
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
                            "DROP TABLE IF EXISTS companion_preferences;
                             DROP TABLE IF EXISTS trust_action_receipts;
                             DROP TABLE IF EXISTS trust_profiles;
                             PRAGMA user_version = 17;",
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
                    "SELECT COUNT(*) FROM agent_runs WHERE id = 'run_keep_v18'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(kept, 1);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn trust_ladder_promotion_undo_demotion_hard_gate_and_companion_reset() {
        let dir = std::env::temp_dir().join(format!("jeobts-trust-v18-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = StateDb::open(&dir.join("state.db")).unwrap();

        let mut last_receipt_id = String::new();
        for i in 1..=5u32 {
            let out = db
                .record_trust_approval_and_receipt(&RecordTrustApprovalInput {
                    bot_slug: "coder".into(),
                    action_class: "file_edit".into(),
                    target_scope: "repo:demo".into(),
                    intent_summary: format!("Edit test file #{i}"),
                    rationale: "Keep unit tests green".into(),
                    reversible: true,
                    explicit_blast: Some(BlastRadius::Medium),
                    delta_preview_json: r#"{"added":18,"removed":4}"#.into(),
                    steering_choice: ApprovalSteeringChoice::ProceedAsRequested,
                    incident_reason: None,
                })
                .unwrap();
            last_receipt_id = out.receipt.receipt_id;
            if i == 5 {
                assert_eq!(
                    out.profile.trust_level,
                    TrustLevel::L2RoutineAutonomous.as_u8()
                );
                assert_eq!(
                    out.evaluation.execution_mode.as_str(),
                    "autonomous_undoable"
                );
            }
        }

        // 1-click Undo immediately demotes to L0.
        let undone = db.undo_trust_receipt(&last_receipt_id).unwrap();
        assert!(undone.receipt.undone_at.is_some());
        assert_eq!(
            undone.profile.trust_level,
            TrustLevel::L0PreviewOnly.as_u8()
        );
        assert_eq!(undone.profile.consecutive_clean_approvals, 0);
        assert_eq!(undone.profile.undo_or_reject_count, 1);

        // Permanent L3HardGate stays locked after 100 approvals.
        for _ in 0..100 {
            let out = db
                .record_trust_approval_and_receipt(&RecordTrustApprovalInput {
                    bot_slug: "ops".into(),
                    action_class: "file_delete".into(),
                    target_scope: "global".into(),
                    intent_summary: "Delete temp archive".into(),
                    rationale: "Cleanup".into(),
                    reversible: true,
                    explicit_blast: Some(BlastRadius::Low),
                    delta_preview_json: "{}".into(),
                    steering_choice: ApprovalSteeringChoice::ProceedAsRequested,
                    incident_reason: None,
                })
                .unwrap();
            assert_eq!(out.profile.trust_level, TrustLevel::L3HardGate.as_u8());
            assert!(out.profile.hard_gate_locked);
            assert_eq!(out.evaluation.guard_ms, 1200);
            assert_eq!(out.evaluation.blast_radius, BlastRadius::High);
        }

        // Companion preferences always private_only + forget + reset.
        let saved = db
            .upsert_companion_preferences(&CompanionPreferencesInput {
                display_callsign: Some("CanaryName".into()),
                tone_style: ToneStyle::WarmKoHaeyo,
                quiet_hours_json: Some(r#"{"start":"23:00","end":"07:00"}"#.into()),
                briefing_cadence_json: Some(r#"{"morning":"08:30"}"#.into()),
                mascot_proactive_tips: true,
            })
            .unwrap();
        assert_eq!(saved.sensitivity, "private_only");
        assert_eq!(saved.display_callsign.as_deref(), Some("CanaryName"));
        assert_eq!(
            db.forget_trust_and_companion_matching("canaryname")
                .unwrap(),
            1
        );
        assert!(db
            .get_companion_preferences()
            .unwrap()
            .display_callsign
            .is_none());
        let reset = db.reset_companion_preferences().unwrap();
        assert_eq!(reset.tone_style, "warm_ko_haeyo");
        assert_eq!(reset.sensitivity, "private_only");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
