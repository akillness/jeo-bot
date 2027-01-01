//! Skill lifecycle ledger backed by `kg.db`, strict `quality_failed` vs `infra_failed`
//! telemetry separation, 14-day fixed-point half-life decay, HITL approve/retire gating,
//! and atomic declarative-only `.quarantine/<batch-id>/` with `0600` write-ahead manifest.

use crate::graph::text_matches_forgotten_key;
use crate::{KgDb, KgError};
use chrono::{DateTime, Utc};
use jeo_bot_policy::{
    can_activate_from_confirm, can_mark_stale, can_permanently_retire, can_quarantine_skill, ct_eq,
    decay_score_14d_milli, has_binary_magic_bytes, is_declarative_skill_path,
    lint_skill_content_for_origin, redact_secrets_and_pii, resolve_quarantine_restore_state,
    sha256_hex, ConfirmIntent, SkillFailureKind, SkillOrigin, SkillState,
};
use jeo_bot_store::{ensure_private_dir, now_iso, random_hex, write_private_file};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub fn validate_skill_name(name: &str) -> Result<(), KgError> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphanumeric() {
        return Err(KgError::InvalidArg(format!("invalid skill name '{name}'")));
    }
    if name.contains("..")
        || name.contains(['/', '\\', '\0'])
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
    {
        return Err(KgError::InvalidArg(format!(
            "invalid characters or traversal in skill name '{name}'"
        )));
    }
    Ok(())
}

pub fn validate_batch_id(batch_id: &str) -> Result<(), KgError> {
    let bytes = batch_id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphanumeric() {
        return Err(KgError::InvalidArg(format!(
            "invalid quarantine batch id '{batch_id}'"
        )));
    }
    if batch_id.contains("..")
        || batch_id.contains(['/', '\\', '\0'])
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'-'))
    {
        return Err(KgError::InvalidArg(format!(
            "invalid characters or traversal in batch id '{batch_id}'"
        )));
    }
    Ok(())
}

fn ensure_direct_child_real_dir(root: &Path, name: &str) -> Result<PathBuf, KgError> {
    let canon_root = fs::canonicalize(root)?;
    let root_meta = fs::symlink_metadata(root)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(KgError::PolicyRejected(
            "skills root must be a real directory (symlinks forbidden)".into(),
        ));
    }
    let child = canon_root.join(name);
    let meta = fs::symlink_metadata(&child)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(KgError::PolicyRejected(format!(
            "skill path '{name}' must be a real directory (symlinks forbidden)"
        )));
    }
    let canon_child = fs::canonicalize(&child)?;
    if canon_child.parent() != Some(canon_root.as_path()) {
        return Err(KgError::PolicyRejected(format!(
            "path traversal blocked: '{name}' escapes root"
        )));
    }
    Ok(canon_child)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRegistryRecord {
    pub id: String,
    pub bot_slug: String,
    pub name: String,
    pub description: String,
    pub state: String,
    pub confirm_intent: String,
    pub origin: String,
    pub protection_class: String,
    pub is_protected: bool,
    pub has_live_refs: bool,
    pub revision: u32,
    pub content_sha256: String,
    pub quarantine_batch_id: Option<String>,
    pub quarantined_at: Option<String>,
    pub total_succeeded: u32,
    pub quality_failed: u32,
    pub infra_failed: u32,
    pub decayed_score_milli: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineManifest {
    pub batch_id: String,
    pub bot_slug: String,
    pub skill_name: String,
    pub content_sha256: String,
    pub file_count: usize,
    #[serde(default)]
    pub pre_quarantine_state: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillEvalRunRecord {
    pub id: String,
    pub skill_id: String,
    pub charter_sha256: String,
    pub d3_stage1_lost: u32,
    pub d3_stage2_preserved_bps: u32,
    pub rubric_score_bps: u32,
    pub comparative_delta_bps: i32,
    pub jev_receipt_sha256: Option<String>,
    pub passed: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDiskInspection {
    pub on_disk_present: bool,
    pub on_disk_sha256: Option<String>,
    pub declarative_only: bool,
    pub lint_findings: Vec<String>,
}

/// One file of a skill, for a person who has to look at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFile {
    pub name: String,
    /// `None` when it is no text.
    pub text: Option<String>,
}

pub fn compute_quarantine_grace_days_elapsed(quarantined_at: Option<&str>) -> u32 {
    quarantined_at
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| (Utc::now() - dt.with_timezone(&Utc)).num_days().max(0) as u32)
        .unwrap_or(0)
}

pub fn skill_state_str(state: SkillState) -> &'static str {
    match state {
        SkillState::Observed => "observed",
        SkillState::Drafted => "drafted",
        SkillState::Linted => "linted",
        SkillState::SandboxedEval => "sandboxed_eval",
        SkillState::NeedsConfirm => "needs_confirm",
        SkillState::Active => "active",
        SkillState::Stale => "stale",
        SkillState::Quarantined => "quarantined",
        SkillState::Retired => "retired",
        SkillState::Rejected => "rejected",
    }
}

pub fn parse_skill_state(raw: &str) -> Result<SkillState, KgError> {
    match raw {
        "observed" => Ok(SkillState::Observed),
        "drafted" => Ok(SkillState::Drafted),
        "linted" => Ok(SkillState::Linted),
        "sandboxed_eval" => Ok(SkillState::SandboxedEval),
        "needs_confirm" => Ok(SkillState::NeedsConfirm),
        "active" => Ok(SkillState::Active),
        "stale" => Ok(SkillState::Stale),
        "quarantined" => Ok(SkillState::Quarantined),
        "retired" => Ok(SkillState::Retired),
        "rejected" => Ok(SkillState::Rejected),
        other => Err(KgError::InvalidArg(format!(
            "unknown skill state '{other}'"
        ))),
    }
}

pub fn confirm_intent_str(intent: ConfirmIntent) -> &'static str {
    match intent {
        ConfirmIntent::NoConfirm => "no_confirm",
        ConfirmIntent::PromoteToActive => "promote_to_active",
        ConfirmIntent::PermanentRetire => "permanent_retire",
    }
}

pub fn parse_confirm_intent(raw: &str) -> Result<ConfirmIntent, KgError> {
    match raw {
        "no_confirm" => Ok(ConfirmIntent::NoConfirm),
        "promote_to_active" => Ok(ConfirmIntent::PromoteToActive),
        "permanent_retire" => Ok(ConfirmIntent::PermanentRetire),
        other => Err(KgError::InvalidArg(format!(
            "unknown confirm intent '{other}'"
        ))),
    }
}

pub fn skill_origin_str(origin: SkillOrigin) -> &'static str {
    match origin {
        SkillOrigin::HumanAuthored => "human_authored",
        SkillOrigin::ExternalReadonly => "external_readonly",
        SkillOrigin::AutoLearned => "auto_learned",
    }
}

/// Compute a deterministic whole-tree SHA-256 while strictly enforcing declarative-only rules
/// (rejecting symlinks, `node_modules`, executables, non-declarative extensions, binary magic,
/// and blocking lint findings).
pub fn verify_and_hash_declarative_skill_tree(
    skill_dir: &Path,
    origin: SkillOrigin,
) -> Result<(String, usize), KgError> {
    let meta = fs::symlink_metadata(skill_dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(KgError::PolicyRejected(
            "skill path must be a real directory (symlinks forbidden)".into(),
        ));
    }
    let mut file_digests: BTreeMap<String, String> = BTreeMap::new();
    collect_skill_tree(skill_dir, skill_dir, origin, &mut file_digests)?;
    if file_digests.is_empty() {
        return Err(KgError::PolicyRejected("skill directory is empty".into()));
    }
    let mut combined = String::new();
    for (rel, digest) in &file_digests {
        combined.push_str(rel);
        combined.push(':');
        combined.push_str(digest);
        combined.push('\n');
    }
    Ok((sha256_hex(combined.as_bytes()), file_digests.len()))
}

fn collect_skill_tree(
    root: &Path,
    dir: &Path,
    origin: SkillOrigin,
    out: &mut BTreeMap<String, String>,
) -> Result<(), KgError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Err(KgError::PolicyRejected(format!(
                "symlink forbidden inside skill tree: '{}'",
                path.display()
            )));
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|_| KgError::Integrity("path escaped skill root".into()))?
            .to_string_lossy()
            .replace('\\', "/");
        if rel
            .split('/')
            .any(|seg| seg == "node_modules" || seg == "..")
        {
            return Err(KgError::PolicyRejected(format!(
                "forbidden path segment inside skill tree: '{rel}'"
            )));
        }
        if meta.is_dir() {
            collect_skill_tree(root, &path, origin, out)?;
        } else if meta.is_file() {
            if !is_declarative_skill_path(&rel) {
                return Err(KgError::PolicyRejected(format!(
                    "non-declarative artifact forbidden in skill tree: '{rel}'"
                )));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 != 0 {
                    return Err(KgError::PolicyRejected(format!(
                        "executable permission bit forbidden on skill file '{rel}'"
                    )));
                }
            }
            let bytes = fs::read(&path)?;
            if has_binary_magic_bytes(&bytes) {
                return Err(KgError::PolicyRejected(format!(
                    "binary magic detected in skill file '{rel}'"
                )));
            }
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                KgError::PolicyRejected(format!("non-UTF-8 content in skill file '{rel}'"))
            })?;
            let findings = lint_skill_content_for_origin(text, origin);
            if !findings.is_empty() {
                return Err(KgError::PolicyRejected(format!(
                    "skill lint blocked '{rel}': {}",
                    findings[0].detail
                )));
            }
            out.insert(rel, sha256_hex(&bytes));
        }
    }
    Ok(())
}

impl KgDb {
    #[allow(clippy::too_many_arguments)]
    pub fn register_skill(
        &self,
        bot_slug: &str,
        name: &str,
        description: &str,
        state: SkillState,
        confirm_intent: ConfirmIntent,
        origin: SkillOrigin,
        protection_class: &str,
        is_protected: bool,
        has_live_refs: bool,
        content_sha256: &str,
        derived_from_key_hash: Option<&str>,
    ) -> Result<SkillRegistryRecord, KgError> {
        let clean_name = name.trim();
        validate_skill_name(clean_name)?;
        let clean_desc = redact_secrets_and_pii(description).text;
        let ts = now_iso();
        let id = format!("skl-{}", random_hex(5)?);
        let state_s = skill_state_str(state);
        let intent_s = confirm_intent_str(confirm_intent);
        let origin_s = skill_origin_str(origin);
        let eff_protected = is_protected || origin == SkillOrigin::HumanAuthored;

        self.with_immediate("sp_skill_reg", |conn| {
            // H8: AutoLearned re-registration must NEVER overwrite or strip protection from
            // HumanAuthored / ExternalReadonly / protected skills.
            let existing: Option<(String, String, i64)> = conn
                .query_row(
                    "SELECT id, origin, is_protected FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                    params![bot_slug, clean_name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((_, ex_origin, ex_prot)) = &existing {
                let ex_protected = *ex_prot != 0
                    || matches!(ex_origin.as_str(), "human_authored" | "external_readonly");
                if ex_protected && origin == SkillOrigin::AutoLearned {
                    return Err(KgError::PolicyRejected(format!(
                        "auto_learned skill cannot overwrite protected/{ex_origin} skill '{clean_name}'"
                    )));
                }
            }
            conn.execute(
                "INSERT INTO skill_registry(
                    id, bot_slug, name, description, state, confirm_intent, origin,
                    protection_class, is_protected, has_live_refs, revision, content_sha256,
                    derived_from_key_hash, state_changed_at, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11, ?12, ?13, ?13, ?13)
                 ON CONFLICT(bot_slug, name) DO UPDATE SET
                   description = excluded.description,
                   state = excluded.state,
                   confirm_intent = excluded.confirm_intent,
                   is_protected = CASE WHEN skill_registry.is_protected = 1 THEN 1 ELSE excluded.is_protected END,
                   has_live_refs = excluded.has_live_refs,
                   content_sha256 = excluded.content_sha256,
                   derived_from_key_hash = COALESCE(excluded.derived_from_key_hash, skill_registry.derived_from_key_hash),
                   updated_at = excluded.updated_at",
                params![
                    id,
                    bot_slug,
                    clean_name,
                    clean_desc,
                    state_s,
                    intent_s,
                    origin_s,
                    protection_class,
                    i64::from(eff_protected),
                    i64::from(has_live_refs),
                    content_sha256,
                    derived_from_key_hash,
                    ts
                ],
            )?;
            let actual_id: String = conn.query_row(
                "SELECT id FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                params![bot_slug, clean_name],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT OR IGNORE INTO skill_usage_rollup(skill_id, decayed_score_milli, base_score_milli, updated_at)
                 VALUES (?1, 1000, 1000, ?2)",
                params![actual_id, ts],
            )?;
            Ok(actual_id)
        })
        .and_then(|sid| self.get_skill_by_id(&sid))
    }

    pub fn get_skill_by_id(&self, skill_id: &str) -> Result<SkillRegistryRecord, KgError> {
        self.conn
            .query_row(
                "SELECT s.id, s.bot_slug, s.name, s.description, s.state, s.confirm_intent,
                        s.origin, s.protection_class, s.is_protected, s.has_live_refs, s.revision,
                        s.content_sha256, s.quarantine_batch_id, s.quarantined_at,
                        COALESCE(u.total_succeeded, 0), COALESCE(u.quality_failed, 0),
                        COALESCE(u.infra_failed, 0), COALESCE(u.decayed_score_milli, 1000)
                 FROM skill_registry s
                 LEFT JOIN skill_usage_rollup u ON u.skill_id = s.id
                 WHERE s.id = ?1",
                params![skill_id],
                map_skill_row,
            )
            .optional()?
            .ok_or_else(|| KgError::NotFound(format!("skill '{skill_id}'")))
    }

    pub fn list_skills(&self, bot_slug: Option<&str>) -> Result<Vec<SkillRegistryRecord>, KgError> {
        let sql_all = "SELECT s.id, s.bot_slug, s.name, s.description, s.state, s.confirm_intent,
                              s.origin, s.protection_class, s.is_protected, s.has_live_refs, s.revision,
                              s.content_sha256, s.quarantine_batch_id, s.quarantined_at,
                              COALESCE(u.total_succeeded, 0), COALESCE(u.quality_failed, 0),
                              COALESCE(u.infra_failed, 0), COALESCE(u.decayed_score_milli, 1000)
                       FROM skill_registry s
                       LEFT JOIN skill_usage_rollup u ON u.skill_id = s.id";
        if let Some(slug) = bot_slug {
            let mut stmt = self
                .conn
                .prepare(&format!("{sql_all} WHERE s.bot_slug = ?1 ORDER BY s.name"))?;
            let rows = stmt.query_map(params![slug], map_skill_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self
                .conn
                .prepare(&format!("{sql_all} ORDER BY s.bot_slug, s.name"))?;
            let rows = stmt.query_map([], map_skill_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    /// Record a skill execution outcome keeping `Quality` and `Infra` failures strictly separated.
    #[allow(clippy::too_many_arguments)]
    pub fn record_skill_outcome(
        &self,
        bot_slug: &str,
        skill_name: &str,
        succeeded: bool,
        failure_kind: Option<SkillFailureKind>,
        route_score: f64,
        tokens_injected: u32,
        tokens_saved: u32,
        latency_ms: u64,
    ) -> Result<bool, KgError> {
        let ts = now_iso();
        self.with_immediate("sp_skill_outcome", |conn| {
            let skill_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                    params![bot_slug, skill_name],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(skill_id) = skill_id else {
                return Ok(false);
            };
            let (outcome, fk_str) = if succeeded {
                ("succeeded", None)
            } else {
                match failure_kind.unwrap_or(SkillFailureKind::Quality) {
                    SkillFailureKind::Quality => ("quality_failed", Some("quality")),
                    SkillFailureKind::Infra => ("infra_failed", Some("infra")),
                }
            };
            conn.execute(
                "INSERT INTO skill_usage_events(
                    skill_id, bot_slug, outcome, failure_kind, route_score,
                    tokens_injected, tokens_saved, latency_ms, user_feedback, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
                params![
                    skill_id,
                    bot_slug,
                    outcome,
                    fk_str,
                    route_score,
                    tokens_injected as i64,
                    tokens_saved as i64,
                    latency_ms as i64,
                    ts
                ],
            )?;
            conn.execute(
                "INSERT INTO skill_usage_rollup(skill_id, total_succeeded, quality_failed, infra_failed, decayed_score_milli, base_score_milli, last_used_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 1000, 1000, ?5, ?5)
                 ON CONFLICT(skill_id) DO UPDATE SET
                   total_succeeded = total_succeeded + excluded.total_succeeded,
                   quality_failed = quality_failed + excluded.quality_failed,
                   infra_failed = infra_failed + excluded.infra_failed,
                   decayed_score_milli = CASE WHEN excluded.total_succeeded > 0 THEN 1000 ELSE decayed_score_milli END,
                   base_score_milli = CASE WHEN excluded.total_succeeded > 0 THEN 1000 ELSE base_score_milli END,
                   last_used_at = CASE WHEN excluded.total_succeeded > 0 THEN excluded.last_used_at ELSE last_used_at END,
                   updated_at = excluded.updated_at",
                params![
                    skill_id,
                    i64::from(succeeded),
                    i64::from(!succeeded && fk_str == Some("quality")),
                    i64::from(!succeeded && fk_str == Some("infra")),
                    ts
                ],
            )?;
            Ok(true)
        })
    }

    /// Evaluate staleness using idempotent 14-day fixed-point half-life decay from
    /// `base_score_milli` (never compounding across repeated calls).
    pub fn evaluate_skill_staleness(
        &self,
        bot_slug: &str,
        skill_name: &str,
        idle_days: u32,
    ) -> Result<SkillState, KgError> {
        let ts = now_iso();
        self.with_immediate("sp_skill_stale", |conn| {
            let (rec, base_score_milli): (SkillRegistryRecord, u32) = conn
                .query_row(
                    "SELECT s.id, s.bot_slug, s.name, s.description, s.state, s.confirm_intent,
                            s.origin, s.protection_class, s.is_protected, s.has_live_refs, s.revision,
                            s.content_sha256, s.quarantine_batch_id, s.quarantined_at,
                            COALESCE(u.total_succeeded, 0), COALESCE(u.quality_failed, 0),
                            COALESCE(u.infra_failed, 0), COALESCE(u.decayed_score_milli, 1000),
                            COALESCE(u.base_score_milli, 1000)
                     FROM skill_registry s
                     LEFT JOIN skill_usage_rollup u ON u.skill_id = s.id
                     WHERE s.bot_slug = ?1 AND s.name = ?2",
                    params![bot_slug, skill_name],
                    |r| Ok((map_skill_row(r)?, r.get::<_, i64>(18)?.max(0) as u32)),
                )
                .optional()?
                .ok_or_else(|| KgError::NotFound(format!("skill '{skill_name}'")))?;

            // M14: Decay idempotently from `base_score_milli`, never compounding previous decayed value.
            let decayed = decay_score_14d_milli(base_score_milli, idle_days);
            let quality_samples = rec.total_succeeded.saturating_add(rec.quality_failed);
            let quality_fail_bps = if quality_samples == 0 {
                0
            } else {
                ((u64::from(rec.quality_failed) * 10_000) / u64::from(quality_samples)) as u32
            };
            conn.execute(
                "UPDATE skill_usage_rollup
                 SET decayed_score_milli = ?1, last_evaluated_at = ?2, updated_at = ?2
                 WHERE skill_id = ?3",
                params![decayed as i64, ts, rec.id],
            )?;
            let current = parse_skill_state(&rec.state)?;
            if current == SkillState::Active
                && can_mark_stale(
                    rec.is_protected,
                    rec.has_live_refs,
                    idle_days,
                    decayed,
                    quality_samples,
                    quality_fail_bps,
                )
            {
                transition_skill_inner(
                    conn,
                    &rec.id,
                    current,
                    SkillState::Stale,
                    ConfirmIntent::NoConfirm,
                    "staleness_or_quality_failure",
                    false,
                    "engine",
                    &ts,
                )?;
                return Ok(SkillState::Stale);
            }
            Ok(current)
        })
    }

    pub fn approve_skill_promote(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
        declarative_only: bool,
        lint_findings: u32,
        observed_content_sha256: Option<&str>,
    ) -> Result<SkillRegistryRecord, KgError> {
        let ts = now_iso();
        let id = self.with_immediate("sp_skill_approve", |conn| {
            let rec: SkillRegistryRecord = load_skill_by_name(conn, bot_slug, skill_name)?;
            let state = parse_skill_state(&rec.state)?;
            let intent = parse_confirm_intent(&rec.confirm_intent)?;
            if !can_activate_from_confirm(
                state,
                intent,
                owner_confirmed,
                declarative_only,
                lint_findings,
            ) {
                return Err(KgError::PolicyRejected(
                    "skill promotion requires NeedsConfirm+PromoteToActive, --confirm-owner, declarative-only, and 0 lint findings".into(),
                ));
            }
            if let Some(obs_hash) = observed_content_sha256 {
                if rec.content_sha256.is_empty()
                    || !ct_eq(obs_hash.as_bytes(), rec.content_sha256.as_bytes())
                {
                    return Err(KgError::Integrity(format!(
                        "skill '{skill_name}' content changed since evaluation (expected {}, got {obs_hash})",
                        rec.content_sha256
                    )));
                }
            }
            transition_skill_inner(
                conn,
                &rec.id,
                state,
                SkillState::Active,
                ConfirmIntent::NoConfirm,
                "owner_approved_promote",
                true,
                "owner",
                &ts,
            )?;
            Ok(rec.id)
        })?;
        self.get_skill_by_id(&id)
    }

    /// H8: Fail-closed promotion from disk: verifies skill directory exists inside `skills_root`,
    /// passes declarative-only lint, and matches the evaluated `content_sha256` in `skill_registry`.
    pub fn approve_skill_promote_from_dir(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        skill_name: &str,
        owner_confirmed: bool,
    ) -> Result<SkillRegistryRecord, KgError> {
        validate_skill_name(skill_name)?;
        if !owner_confirmed {
            return Err(KgError::PolicyRejected(
                "skill promotion requires explicit --confirm-owner confirmation".into(),
            ));
        }
        let skill_dir = ensure_direct_child_real_dir(skills_root, skill_name).map_err(|e| {
            KgError::PolicyRejected(format!(
                "cannot approve missing or unsafe skill directory '{skill_name}': {e}"
            ))
        })?;
        let (actual_hash, _) =
            verify_and_hash_declarative_skill_tree(&skill_dir, SkillOrigin::AutoLearned)?;
        self.approve_skill_promote(
            bot_slug,
            skill_name,
            owner_confirmed,
            true,
            0,
            Some(&actual_hash),
        )
    }

    /// H8: Permanently retire a skill only after >= 14 days elapsed since authoritative DB `quarantined_at`.
    pub fn retire_skill(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
    ) -> Result<SkillRegistryRecord, KgError> {
        self.retire_skill_expected(bot_slug, skill_name, owner_confirmed, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_skill_eval_run(
        &self,
        skill_id: &str,
        charter_sha256: &str,
        d3_stage1_lost: u32,
        d3_stage2_preserved_bps: u32,
        rubric_score_bps: u32,
        comparative_delta_bps: i32,
        jev_receipt_sha256: Option<&str>,
        passed: bool,
    ) -> Result<SkillEvalRunRecord, KgError> {
        let id = format!("eval-{}", random_hex(5)?);
        let ts = now_iso();
        self.with_immediate("sp_skill_eval_run", |conn| {
            conn.execute(
                "INSERT INTO skill_eval_runs(
                    id, skill_id, charter_sha256, d3_stage1_lost, d3_stage2_preserved_bps,
                    rubric_score_bps, comparative_delta_bps, jev_receipt_sha256, passed, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    skill_id,
                    charter_sha256,
                    d3_stage1_lost as i64,
                    d3_stage2_preserved_bps as i64,
                    rubric_score_bps as i64,
                    comparative_delta_bps as i64,
                    jev_receipt_sha256,
                    i64::from(passed),
                    ts
                ],
            )?;
            Ok(())
        })?;
        Ok(SkillEvalRunRecord {
            id,
            skill_id: skill_id.to_string(),
            charter_sha256: charter_sha256.to_string(),
            d3_stage1_lost,
            d3_stage2_preserved_bps,
            rubric_score_bps,
            comparative_delta_bps,
            jev_receipt_sha256: jev_receipt_sha256.map(str::to_string),
            passed,
            created_at: ts,
        })
    }

    pub fn latest_skill_eval_run(
        &self,
        skill_id: &str,
    ) -> Result<Option<SkillEvalRunRecord>, KgError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, skill_id, charter_sha256, d3_stage1_lost, d3_stage2_preserved_bps,
                        rubric_score_bps, comparative_delta_bps, jev_receipt_sha256, passed, created_at
                 FROM skill_eval_runs
                 WHERE skill_id = ?1
                 ORDER BY rowid DESC LIMIT 1",
                params![skill_id],
                |r| {
                    Ok(SkillEvalRunRecord {
                        id: r.get(0)?,
                        skill_id: r.get(1)?,
                        charter_sha256: r.get(2)?,
                        d3_stage1_lost: r.get::<_, i64>(3)?.max(0) as u32,
                        d3_stage2_preserved_bps: r.get::<_, i64>(4)?.max(0) as u32,
                        rubric_score_bps: r.get::<_, i64>(5)?.max(0) as u32,
                        comparative_delta_bps: r.get::<_, i64>(6)? as i32,
                        jev_receipt_sha256: r.get(7)?,
                        passed: r.get::<_, i64>(8)? != 0,
                        created_at: r.get(9)?,
                    })
                },
            )
            .optional()?)
    }

    /// Non-mutating disk inspection for HITL cards. Fails closed into findings rather than erroring.
    pub fn inspect_skill_dir_lint(
        &self,
        skills_root: &Path,
        skill_name: &str,
        origin: SkillOrigin,
    ) -> SkillDiskInspection {
        self.read_skill_dir(skills_root, skill_name, origin).0
    }

    /// The same with the files, read once: the fingerprint is the one of these texts. The file
    /// that a bot reads first comes first.
    pub fn read_skill_dir(
        &self,
        skills_root: &Path,
        skill_name: &str,
        origin: SkillOrigin,
    ) -> (SkillDiskInspection, Vec<SkillFile>) {
        let skill_dir = match validate_skill_name(skill_name)
            .and_then(|()| ensure_direct_child_real_dir(skills_root, skill_name))
        {
            Ok(d) => d,
            Err(err) => {
                let missing = SkillDiskInspection {
                    on_disk_present: false,
                    on_disk_sha256: None,
                    declarative_only: false,
                    lint_findings: vec![err.to_string()],
                };
                return (missing, Vec::new());
            }
        };
        let mut files = Vec::new();
        let mut findings = Vec::new();
        let mut file_digests: BTreeMap<String, String> = BTreeMap::new();
        let mut declarative_only = true;
        fn walk_inspect(
            root: &Path,
            dir: &Path,
            origin: SkillOrigin,
            declarative_only: &mut bool,
            findings: &mut Vec<String>,
            out: &mut BTreeMap<String, String>,
            files: &mut Vec<SkillFile>,
        ) {
            let Ok(entries) = fs::read_dir(dir) else {
                *declarative_only = false;
                findings.push("unreadable skill directory".to_string());
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let rel = path
                    .strip_prefix(root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| "escaped".to_string());
                if meta.file_type().is_symlink() {
                    *declarative_only = false;
                    findings.push(format!("symlink forbidden: {rel}"));
                    continue;
                }
                if rel
                    .split('/')
                    .any(|seg| seg == "node_modules" || seg == "..")
                {
                    *declarative_only = false;
                    findings.push(format!("forbidden path segment: {rel}"));
                    continue;
                }
                if meta.is_dir() {
                    walk_inspect(root, &path, origin, declarative_only, findings, out, files);
                } else if meta.is_file() {
                    if !is_declarative_skill_path(&rel) {
                        *declarative_only = false;
                        findings.push(format!("non-declarative artifact: {rel}"));
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if meta.permissions().mode() & 0o111 != 0 {
                            *declarative_only = false;
                            findings.push(format!("executable permission bit set: {rel}"));
                        }
                    }
                    let Ok(bytes) = fs::read(&path) else {
                        *declarative_only = false;
                        findings.push(format!("unreadable file: {rel}"));
                        continue;
                    };
                    out.insert(rel.clone(), sha256_hex(&bytes));
                    let text = std::str::from_utf8(&bytes).ok();
                    files.push(SkillFile {
                        name: rel.clone(),
                        text: text.map(str::to_string),
                    });
                    if has_binary_magic_bytes(&bytes) {
                        *declarative_only = false;
                        findings.push(format!("binary magic detected: {rel}"));
                        continue;
                    }
                    match text {
                        Some(text) => {
                            for f in lint_skill_content_for_origin(text, origin) {
                                findings.push(format!("{rel}: {} ({})", f.class, f.detail));
                            }
                        }
                        None => {
                            *declarative_only = false;
                            findings.push(format!("non-UTF-8 file: {rel}"));
                        }
                    }
                }
            }
        }
        walk_inspect(
            &skill_dir,
            &skill_dir,
            origin,
            &mut declarative_only,
            &mut findings,
            &mut file_digests,
            &mut files,
        );
        files.sort_by_key(|f| (!f.name.starts_with("SKILL."), f.name.clone()));
        let on_disk_sha256 = if file_digests.is_empty() {
            declarative_only = false;
            findings.push("skill directory is empty".to_string());
            None
        } else {
            let mut combined = String::new();
            for (rel, digest) in &file_digests {
                combined.push_str(rel);
                combined.push(':');
                combined.push_str(digest);
                combined.push('\n');
            }
            Some(sha256_hex(combined.as_bytes()))
        };
        let inspection = SkillDiskInspection {
            on_disk_present: true,
            on_disk_sha256,
            declarative_only,
            lint_findings: findings,
        };
        (inspection, files)
    }

    /// Fail-closed HITL promotion verifying explicit `owner_confirmed`, declarative-only tree,
    /// zero blocking lint findings, and TOCTOU `expected_content_sha256` match against disk AND DB.
    pub fn approve_skill_promote_from_dir_expected(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        skill_name: &str,
        owner_confirmed: bool,
        expected_content_sha256: &str,
    ) -> Result<SkillRegistryRecord, KgError> {
        validate_skill_name(skill_name)?;
        if !owner_confirmed {
            return Err(KgError::PolicyRejected(
                "skill promotion requires explicit owner_confirmed confirmation".into(),
            ));
        }
        let expected = expected_content_sha256.trim();
        if expected.is_empty() {
            return Err(KgError::InvalidArg(
                "expected_content_sha256 cannot be empty".into(),
            ));
        }
        let skill_dir = ensure_direct_child_real_dir(skills_root, skill_name).map_err(|e| {
            KgError::PolicyRejected(format!(
                "cannot approve missing or unsafe skill directory '{skill_name}': {e}"
            ))
        })?;
        let (actual_hash, _) =
            verify_and_hash_declarative_skill_tree(&skill_dir, SkillOrigin::AutoLearned)?;
        if !ct_eq(actual_hash.as_bytes(), expected.as_bytes()) {
            return Err(KgError::Integrity(format!(
                "TOCTOU content_sha256 mismatch for '{skill_name}' (expected {expected}, disk {actual_hash})"
            )));
        }
        self.approve_skill_promote(
            bot_slug,
            skill_name,
            owner_confirmed,
            true,
            0,
            Some(&actual_hash),
        )
    }

    /// H8 + Phase C: Permanently retire a skill only after >= 14 days elapsed since authoritative
    /// DB `quarantined_at`, enforcing optional TOCTOU `expected_content_sha256` match.
    pub fn retire_skill_expected(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
        expected_content_sha256: Option<&str>,
    ) -> Result<SkillRegistryRecord, KgError> {
        validate_skill_name(skill_name)?;
        let ts = now_iso();
        let id = self.with_immediate("sp_skill_retire", |conn| {
            let rec: SkillRegistryRecord = load_skill_by_name(conn, bot_slug, skill_name)?;
            if let Some(exp) = expected_content_sha256 {
                let clean = exp.trim();
                if clean.is_empty()
                    || rec.content_sha256.is_empty()
                    || !ct_eq(clean.as_bytes(), rec.content_sha256.as_bytes())
                {
                    return Err(KgError::Integrity(format!(
                        "TOCTOU content_sha256 mismatch for '{skill_name}' (expected {clean}, db {})",
                        rec.content_sha256
                    )));
                }
            }
            let state = parse_skill_state(&rec.state)?;
            let intent = parse_confirm_intent(&rec.confirm_intent)?;
            let quarantine_days =
                compute_quarantine_grace_days_elapsed(rec.quarantined_at.as_deref());
            if !can_permanently_retire(
                state,
                intent,
                owner_confirmed,
                rec.is_protected,
                rec.has_live_refs,
                quarantine_days,
            ) {
                return Err(KgError::PolicyRejected(format!(
                    "permanent retirement requires NeedsConfirm+PermanentRetire, owner_confirmed, unprotected, no live refs, and >= 14d quarantine (db_quarantine_days={quarantine_days})"
                )));
            }
            transition_skill_inner(
                conn,
                &rec.id,
                state,
                SkillState::Retired,
                ConfirmIntent::NoConfirm,
                "owner_approved_retire",
                true,
                "owner",
                &ts,
            )?;
            Ok(rec.id)
        })?;
        self.get_skill_by_id(&id)
    }

    pub fn reject_skill_confirm(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
        expected_content_sha256: Option<&str>,
        reason: &str,
    ) -> Result<SkillRegistryRecord, KgError> {
        validate_skill_name(skill_name)?;
        if !owner_confirmed {
            return Err(KgError::PolicyRejected(
                "skill rejection requires explicit owner_confirmed confirmation".into(),
            ));
        }
        let clean_reason = redact_secrets_and_pii(reason).text;
        let ts = now_iso();
        let id = self.with_immediate("sp_skill_reject_confirm", |conn| {
            let rec: SkillRegistryRecord = load_skill_by_name(conn, bot_slug, skill_name)?;
            if let Some(exp) = expected_content_sha256 {
                let clean = exp.trim();
                if clean.is_empty()
                    || rec.content_sha256.is_empty()
                    || !ct_eq(clean.as_bytes(), rec.content_sha256.as_bytes())
                {
                    return Err(KgError::Integrity(format!(
                        "TOCTOU content_sha256 mismatch for '{skill_name}' (expected {clean}, db {})",
                        rec.content_sha256
                    )));
                }
            }
            let state = parse_skill_state(&rec.state)?;
            let intent = parse_confirm_intent(&rec.confirm_intent)?;
            if state != SkillState::NeedsConfirm {
                return Err(KgError::PolicyRejected(format!(
                    "skill '{skill_name}' is in state '{}', expected 'needs_confirm'",
                    rec.state
                )));
            }
            let next_state = match intent {
                ConfirmIntent::PromoteToActive => SkillState::Rejected,
                ConfirmIntent::PermanentRetire => SkillState::Quarantined,
                ConfirmIntent::NoConfirm => {
                    return Err(KgError::PolicyRejected(
                        "skill has no pending confirm intent".into(),
                    ));
                }
            };
            let note = if clean_reason.trim().is_empty() {
                "owner_rejected_confirm"
            } else {
                clean_reason.trim()
            };
            transition_skill_inner(
                conn,
                &rec.id,
                state,
                next_state,
                ConfirmIntent::NoConfirm,
                note,
                true,
                "owner",
                &ts,
            )?;
            Ok(rec.id)
        })?;
        self.get_skill_by_id(&id)
    }

    pub fn defer_skill_confirm(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
        expected_content_sha256: Option<&str>,
        reason: &str,
    ) -> Result<SkillRegistryRecord, KgError> {
        validate_skill_name(skill_name)?;
        if !owner_confirmed {
            return Err(KgError::PolicyRejected(
                "skill deferral requires explicit owner_confirmed confirmation".into(),
            ));
        }
        let clean_reason = redact_secrets_and_pii(reason).text;
        let ts = now_iso();
        let id = self.with_immediate("sp_skill_defer_confirm", |conn| {
            let rec: SkillRegistryRecord = load_skill_by_name(conn, bot_slug, skill_name)?;
            if let Some(exp) = expected_content_sha256 {
                let clean = exp.trim();
                if clean.is_empty()
                    || rec.content_sha256.is_empty()
                    || !ct_eq(clean.as_bytes(), rec.content_sha256.as_bytes())
                {
                    return Err(KgError::Integrity(format!(
                        "TOCTOU content_sha256 mismatch for '{skill_name}' (expected {clean}, db {})",
                        rec.content_sha256
                    )));
                }
            }
            let state = parse_skill_state(&rec.state)?;
            let intent = parse_confirm_intent(&rec.confirm_intent)?;
            if state != SkillState::NeedsConfirm {
                return Err(KgError::PolicyRejected(format!(
                    "skill '{skill_name}' is in state '{}', expected 'needs_confirm'",
                    rec.state
                )));
            }
            let note = if clean_reason.trim().is_empty() {
                "owner_deferred_confirm"
            } else {
                clean_reason.trim()
            };
            transition_skill_inner(
                conn,
                &rec.id,
                state,
                SkillState::NeedsConfirm,
                intent,
                note,
                true,
                "owner",
                &ts,
            )?;
            Ok(rec.id)
        })?;
        self.get_skill_by_id(&id)
    }

    pub fn restore_quarantined_skill_expected(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        batch_id: &str,
        owner_confirmed: bool,
        expected_content_sha256: Option<&str>,
    ) -> Result<QuarantineManifest, KgError> {
        if !owner_confirmed {
            return Err(KgError::PolicyRejected(
                "quarantine restore via HITL requires explicit owner_confirmed confirmation".into(),
            ));
        }
        validate_batch_id(batch_id)?;
        if let Some(exp) = expected_content_sha256 {
            let clean = exp.trim();
            if clean.is_empty() {
                return Err(KgError::InvalidArg(
                    "expected_content_sha256 cannot be empty".into(),
                ));
            }
            let db_hash: Option<String> = self
                .conn
                .query_row(
                    "SELECT content_sha256 FROM skill_registry
                     WHERE bot_slug = ?1 AND quarantine_batch_id = ?2 AND state = 'quarantined'",
                    params![bot_slug, batch_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(db_hash) = db_hash else {
                return Err(KgError::NotFound(format!(
                    "quarantined skill batch '{batch_id}' for bot '{bot_slug}'"
                )));
            };
            if db_hash.is_empty() || !ct_eq(clean.as_bytes(), db_hash.as_bytes()) {
                return Err(KgError::Integrity(format!(
                    "TOCTOU content_sha256 mismatch for quarantine batch '{batch_id}' (expected {clean}, db {db_hash})"
                )));
            }
        }
        self.restore_quarantined_skill(bot_slug, skills_root, batch_id)
    }

    /// Atomically move a skill directory into `<skills_root>/.quarantine/<batch-id>/<skill>`
    /// with a `0600` write-ahead `manifest.json`, strict traversal checks, and DB `content_sha256`
    /// + `pre_quarantine_state` recording.
    pub fn quarantine_skill(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        skill_name: &str,
        reason: &str,
    ) -> Result<QuarantineManifest, KgError> {
        validate_skill_name(skill_name)?;
        let src = ensure_direct_child_real_dir(skills_root, skill_name)?;
        let (content_sha256, file_count) =
            verify_and_hash_declarative_skill_tree(&src, SkillOrigin::HumanAuthored)
                .or_else(|_| hash_raw_dir_for_quarantine(&src))?;

        let raw_pre_state: Option<(String, String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT state, confirm_intent, is_protected, has_live_refs FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                params![bot_slug, skill_name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let pre_state_pair: Option<(SkillState, ConfirmIntent)> = match raw_pre_state {
            Some((s, i, is_prot, has_refs)) => {
                let parsed_state = parse_skill_state(&s)?;
                let parsed_intent = parse_confirm_intent(&i)?;
                let is_protected = is_prot != 0;
                let has_live_refs = has_refs != 0;
                if !can_quarantine_skill(parsed_state, is_protected, has_live_refs) {
                    return Err(KgError::PolicyRejected(format!(
                        "cannot quarantine skill '{skill_name}': state={} is_protected={is_protected} has_live_refs={has_live_refs}",
                        skill_state_str(parsed_state)
                    )));
                }
                Some((parsed_state, parsed_intent))
            }
            None => None,
        };
        let pre_state_str = pre_state_pair
            .map(|(s, _)| skill_state_str(s))
            .unwrap_or("drafted");
        let pre_intent_str = pre_state_pair
            .map(|(_, i)| confirm_intent_str(i))
            .unwrap_or("no_confirm");

        let batch_id = format!("q-{}", random_hex(5)?);
        let q_root = skills_root.join(".quarantine").join(&batch_id);
        ensure_private_dir(&q_root)?;
        let manifest = QuarantineManifest {
            batch_id: batch_id.clone(),
            bot_slug: bot_slug.to_string(),
            skill_name: skill_name.to_string(),
            content_sha256: content_sha256.clone(),
            file_count,
            pre_quarantine_state: Some(pre_state_str.to_string()),
            created_at: now_iso(),
        };
        // Write-ahead 0600 manifest BEFORE moving the directory.
        write_private_file(
            &q_root.join("manifest.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        let dst = q_root.join(skill_name);
        fs::rename(&src, &dst)?;

        let ts = now_iso();
        let db_res = self.with_immediate("sp_skill_quarantine", |conn| {
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                    params![bot_slug, skill_name],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(rec_id) = existing_id {
                let from_s = pre_state_pair.map(|(s, _)| s).unwrap_or(SkillState::Drafted);
                conn.execute(
                    "UPDATE skill_registry
                     SET quarantine_batch_id = ?1, quarantined_at = ?2, content_sha256 = ?3,
                         pre_quarantine_state = ?4, pre_quarantine_confirm_intent = ?5
                     WHERE id = ?6",
                    params![batch_id, ts, content_sha256, pre_state_str, pre_intent_str, rec_id],
                )?;
                transition_skill_inner(
                    conn,
                    &rec_id,
                    from_s,
                    SkillState::Quarantined,
                    ConfirmIntent::NoConfirm,
                    reason,
                    false,
                    "engine",
                    &ts,
                )?;
            } else {
                let new_id = format!("skl-{}", random_hex(5)?);
                conn.execute(
                    "INSERT INTO skill_registry(
                        id, bot_slug, name, description, state, confirm_intent, origin,
                        protection_class, is_protected, has_live_refs, revision, content_sha256,
                        quarantine_batch_id, quarantined_at, pre_quarantine_state,
                        pre_quarantine_confirm_intent, state_changed_at, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, '', 'quarantined', 'no_confirm', 'auto_learned',
                               'none', 0, 0, 1, ?4, ?5, ?6, 'drafted', 'no_confirm', ?6, ?6, ?6)",
                    params![new_id, bot_slug, skill_name, content_sha256, batch_id, ts],
                )?;
                conn.execute(
                    "INSERT INTO skill_transitions(skill_id, from_state, to_state, reason, owner_confirmed, actor, created_at)
                     VALUES (?1, 'drafted', 'quarantined', ?2, 0, 'engine', ?3)",
                    params![new_id, reason, ts],
                )?;
            }
            Ok(())
        });
        if let Err(err) = db_res {
            let _ = fs::rename(&dst, &src);
            let _ = fs::remove_dir_all(&q_root);
            return Err(err);
        }
        Ok(manifest)
    }

    /// Restore a quarantined skill after verifying traversal safety, declarative-only enforcement,
    /// and exact `content_sha256` match against BOTH the manifest AND the authoritative DB record.
    /// Restores the skill's `pre_quarantine_state` (NEVER auto-promoting to `Active`).
    pub fn restore_quarantined_skill(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        batch_id: &str,
    ) -> Result<QuarantineManifest, KgError> {
        validate_batch_id(batch_id)?;
        let canon_skills_root = fs::canonicalize(skills_root)?;
        let q_parent = canon_skills_root.join(".quarantine");
        let q_root = ensure_direct_child_real_dir(&q_parent, batch_id)?;
        let manifest_path = q_root.join("manifest.json");
        let meta = fs::symlink_metadata(&manifest_path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(KgError::Integrity(
                "quarantine manifest is not a regular file".into(),
            ));
        }
        let manifest: QuarantineManifest = serde_json::from_slice(&fs::read(&manifest_path)?)?;
        validate_skill_name(&manifest.skill_name)?;
        if manifest.batch_id != batch_id || manifest.bot_slug != bot_slug {
            return Err(KgError::Integrity(
                "quarantine manifest batch_id or bot_slug mismatch".into(),
            ));
        }

        // H6: Pin manifest & tree hash against authoritative DB skill_registry record.
        let (db_id, db_state, db_batch, db_hash, db_pre_state, db_pre_intent): (
            String,
            String,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
        ) = self
            .conn
            .query_row(
                "SELECT id, state, quarantine_batch_id, content_sha256, pre_quarantine_state, pre_quarantine_confirm_intent
                 FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                params![bot_slug, manifest.skill_name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?
            .ok_or_else(|| {
                KgError::Integrity(format!(
                    "no authoritative DB record for quarantined skill '{}'",
                    manifest.skill_name
                ))
            })?;
        if db_state != "quarantined" || db_batch.as_deref() != Some(batch_id) || db_hash.is_empty()
        {
            return Err(KgError::Integrity(format!(
                "DB quarantine state/batch mismatch for '{}'",
                manifest.skill_name
            )));
        }
        if !ct_eq(manifest.content_sha256.as_bytes(), db_hash.as_bytes()) {
            return Err(KgError::Integrity(format!(
                "quarantine manifest sha256 does not match DB record for '{}' (db {db_hash}, manifest {})",
                manifest.skill_name, manifest.content_sha256
            )));
        }

        let src = ensure_direct_child_real_dir(&q_root, &manifest.skill_name)?;
        let (actual_hash, _) =
            verify_and_hash_declarative_skill_tree(&src, SkillOrigin::AutoLearned)?;
        if !ct_eq(actual_hash.as_bytes(), db_hash.as_bytes()) {
            return Err(KgError::Integrity(format!(
                "quarantine content_sha256 mismatch for '{}' (expected {db_hash}, got {actual_hash})",
                manifest.skill_name
            )));
        }
        let dst = canon_skills_root.join(&manifest.skill_name);
        if dst.parent() != Some(canon_skills_root.as_path()) {
            return Err(KgError::PolicyRejected(
                "restore destination escaped skills root".into(),
            ));
        }
        if fs::symlink_metadata(&dst).is_ok() {
            return Err(KgError::InvalidArg(format!(
                "destination skill '{}' already exists",
                dst.display()
            )));
        }
        fs::rename(&src, &dst)?;

        // H8: Restore pre-quarantine state (NEVER auto-elevate Drafted/Linted/NeedsConfirm -> Active).
        let restored_state = resolve_quarantine_restore_state(
            db_pre_state
                .as_deref()
                .and_then(|s| parse_skill_state(s).ok())
                .unwrap_or(SkillState::Drafted),
        );
        let restored_intent = db_pre_intent
            .as_deref()
            .and_then(|s| parse_confirm_intent(s).ok())
            .unwrap_or(ConfirmIntent::NoConfirm);
        let ts = now_iso();
        // L5: Keep `.quarantine/<batch_id>/manifest.json` until AFTER DB commit succeeds,
        // and roll back the directory rename if the DB transaction fails.
        if let Err(db_err) = self.with_immediate("sp_skill_restore", |conn| {
            conn.execute(
                "UPDATE skill_registry
                 SET quarantine_batch_id = NULL, quarantined_at = NULL,
                     pre_quarantine_state = NULL, pre_quarantine_confirm_intent = NULL
                 WHERE id = ?1",
                params![db_id],
            )?;
            transition_skill_inner(
                conn,
                &db_id,
                SkillState::Quarantined,
                restored_state,
                restored_intent,
                "restored_hash_verified",
                false,
                "restore",
                &ts,
            )?;
            Ok(())
        }) {
            let _ = fs::rename(&dst, &src);
            return Err(db_err);
        }
        let _ = fs::remove_dir_all(&q_root);
        Ok(manifest)
    }

    /// H2 + R2-M5: Scrub matching plaintext (token-boundary single lines and minimal multi-line
    /// windows) inside `<skills_root>/.quarantine/*`. Re-pins `content_sha256` ONLY when the
    /// pre-scrub on-disk tree matched the authoritative DB `skill_registry.content_sha256`,
    /// so forgetting a key can never bless an already-tampered quarantine tree.
    pub fn scrub_quarantine_files_for_key(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        norm_key: &str,
    ) -> Result<usize, KgError> {
        let norm = jeo_bot_store::normalize_memory_fact(norm_key);
        if norm.is_empty() {
            return Ok(0);
        }
        let q_dir = skills_root.join(".quarantine");
        if !q_dir.is_dir() {
            return Ok(0);
        }
        let mut scrubbed_files = 0usize;
        for entry in fs::read_dir(&q_dir)? {
            let entry = entry?;
            let batch_path = entry.path();
            let Ok(bmeta) = fs::symlink_metadata(&batch_path) else {
                continue;
            };
            if bmeta.file_type().is_symlink() || !bmeta.is_dir() {
                continue;
            }
            let manifest_path = batch_path.join("manifest.json");
            let manifest_opt: Option<QuarantineManifest> = if fs::symlink_metadata(&manifest_path)
                .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
            {
                fs::read(&manifest_path)
                    .ok()
                    .and_then(|raw| serde_json::from_slice::<QuarantineManifest>(&raw).ok())
            } else {
                None
            };

            // R2-M5: Verify integrity against authoritative DB hash BEFORE scrubbing.
            let pre_scrub_verified = if let Some(ref man) = manifest_opt {
                if validate_skill_name(&man.skill_name).is_ok()
                    && validate_batch_id(&man.batch_id).is_ok()
                    && man.bot_slug == bot_slug
                {
                    let db_row: Option<(String, Option<String>, String)> = self
                        .conn
                        .query_row(
                            "SELECT state, quarantine_batch_id, content_sha256
                             FROM skill_registry WHERE bot_slug = ?1 AND name = ?2",
                            params![bot_slug, man.skill_name],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?;
                    if let Some((db_state, db_batch, db_hash)) = db_row {
                        let skill_dir = batch_path.join(&man.skill_name);
                        if db_state == "quarantined"
                            && db_batch.as_deref() == Some(man.batch_id.as_str())
                            && !db_hash.is_empty()
                            && ct_eq(man.content_sha256.as_bytes(), db_hash.as_bytes())
                            && skill_dir.is_dir()
                        {
                            verify_and_hash_declarative_skill_tree(
                                &skill_dir,
                                SkillOrigin::AutoLearned,
                            )
                            .is_ok_and(|(pre_hash, _)| {
                                ct_eq(pre_hash.as_bytes(), db_hash.as_bytes())
                            })
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };

            let mut batch_modified = false;
            scrub_dir_files(
                &batch_path,
                &norm,
                0,
                &mut scrubbed_files,
                &mut batch_modified,
            )?;

            if let Some(mut man) = manifest_opt {
                let name_matched = text_matches_forgotten_key(&man.skill_name, &norm);
                if batch_modified || name_matched {
                    if pre_scrub_verified && !name_matched {
                        let skill_dir = batch_path.join(&man.skill_name);
                        if let Ok((new_hash, fcount)) = verify_and_hash_declarative_skill_tree(
                            &skill_dir,
                            SkillOrigin::AutoLearned,
                        ) {
                            man.content_sha256 = new_hash.clone();
                            man.file_count = fcount;
                            let _ = self.conn.execute(
                                "UPDATE skill_registry SET content_sha256 = ?1
                                 WHERE bot_slug = ?2 AND name = ?3 AND quarantine_batch_id = ?4",
                                params![new_hash, bot_slug, man.skill_name, man.batch_id],
                            );
                        } else {
                            man.content_sha256 = "tampered-do-not-restore".to_string();
                        }
                    } else {
                        // Never re-pin DB hash when tree was already tampered or skill_name was scrubbed.
                        if name_matched {
                            man.skill_name = "forgotten-skill".to_string();
                        }
                        if !pre_scrub_verified {
                            man.content_sha256 = "tampered-do-not-restore".to_string();
                        }
                    }
                    if let Ok(bytes) = serde_json::to_vec_pretty(&man) {
                        let _ = write_private_file(&manifest_path, &bytes);
                    }
                }
            }
        }
        Ok(scrubbed_files)
    }

    pub fn quarantine_derived_drafts_for_key(
        &self,
        bot_slug: &str,
        key_hash: &str,
        skills_root: &Path,
    ) -> Result<usize, KgError> {
        let names: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT name FROM skill_registry
                 WHERE bot_slug = ?1 AND derived_from_key_hash = ?2
                   AND state IN ('observed','drafted','linted','sandboxed_eval','needs_confirm')",
            )?;
            let rows = stmt.query_map(params![bot_slug, key_hash], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut count = 0usize;
        for name in names {
            if skills_root.join(&name).exists() {
                let _ = self.quarantine_skill(
                    bot_slug,
                    skills_root,
                    &name,
                    "derived_from_forgotten_memory",
                )?;
            } else {
                let ts = now_iso();
                self.with_immediate("sp_skill_q_draft", |conn| {
                    if let Ok(rec) = load_skill_by_name(conn, bot_slug, &name) {
                        let from_s = parse_skill_state(&rec.state)?;
                        transition_skill_inner(
                            conn,
                            &rec.id,
                            from_s,
                            SkillState::Quarantined,
                            ConfirmIntent::NoConfirm,
                            "derived_from_forgotten_memory",
                            false,
                            "engine",
                            &ts,
                        )?;
                    }
                    Ok(())
                })?;
            }
            let _ = self.with_immediate("sp_skill_q_scrub", |conn| {
                conn.execute(
                    "UPDATE skill_registry SET description = '[forgotten]' WHERE bot_slug = ?1 AND name = ?2",
                    params![bot_slug, name],
                )?;
                conn.execute_batch(
                    "INSERT INTO skill_catalog_fts(skill_catalog_fts) VALUES('optimize');",
                )?;
                Ok(())
            });
            count += 1;
        }
        Ok(count)
    }
}

fn scrub_dir_files(
    dir: &Path,
    norm_key: &str,
    depth: usize,
    scrubbed_files: &mut usize,
    modified: &mut bool,
) -> Result<(), KgError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scrub_dir_files(&path, norm_key, depth + 1, scrubbed_files, modified)?;
        } else if meta.is_file() {
            // R3-L1: Skip ONLY the batch-root manifest.json (depth == 0), never a skill's own manifest.json.
            if depth == 0 && path.file_name().and_then(|n| n.to_str()) == Some("manifest.json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
            let drop_flags = jeo_bot_store::find_minimal_matching_line_indices(&lines, norm_key);
            if !drop_flags.iter().any(|d| *d) {
                continue;
            }
            for (line, drop_it) in lines.iter_mut().zip(drop_flags) {
                if drop_it {
                    *line = "[forgotten]".to_string();
                }
            }
            let updated = if lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", lines.join("\n"))
            };
            write_private_file(&path, updated.as_bytes())?;
            *scrubbed_files += 1;
            *modified = true;
        }
    }
    Ok(())
}

fn hash_raw_dir_for_quarantine(dir: &Path) -> Result<(String, usize), KgError> {
    let mut map = BTreeMap::new();
    fn walk(root: &Path, d: &Path, out: &mut BTreeMap<String, String>) -> Result<(), KgError> {
        for entry in fs::read_dir(d)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(root, &path, out)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| KgError::Integrity("escaped root".into()))?
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path)?;
                out.insert(rel, sha256_hex(&bytes));
            }
        }
        Ok(())
    }
    walk(dir, dir, &mut map)?;
    let mut combined = String::new();
    for (k, v) in &map {
        combined.push_str(k);
        combined.push(':');
        combined.push_str(v);
        combined.push('\n');
    }
    Ok((sha256_hex(combined.as_bytes()), map.len()))
}

#[allow(clippy::too_many_arguments)]
fn transition_skill_inner(
    conn: &rusqlite::Connection,
    skill_id: &str,
    from_state: SkillState,
    to_state: SkillState,
    intent: ConfirmIntent,
    reason: &str,
    owner_confirmed: bool,
    actor: &str,
    ts: &str,
) -> Result<(), KgError> {
    conn.execute(
        "UPDATE skill_registry SET state = ?1, confirm_intent = ?2, state_changed_at = ?3, updated_at = ?3
         WHERE id = ?4",
        params![skill_state_str(to_state), confirm_intent_str(intent), ts, skill_id],
    )?;
    conn.execute(
        "INSERT INTO skill_transitions(skill_id, from_state, to_state, reason, owner_confirmed, actor, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            skill_id,
            skill_state_str(from_state),
            skill_state_str(to_state),
            reason,
            i64::from(owner_confirmed),
            actor,
            ts
        ],
    )?;
    Ok(())
}

fn load_skill_by_name(
    conn: &rusqlite::Connection,
    bot_slug: &str,
    skill_name: &str,
) -> Result<SkillRegistryRecord, KgError> {
    conn.query_row(
        "SELECT s.id, s.bot_slug, s.name, s.description, s.state, s.confirm_intent,
                s.origin, s.protection_class, s.is_protected, s.has_live_refs, s.revision,
                s.content_sha256, s.quarantine_batch_id, s.quarantined_at,
                COALESCE(u.total_succeeded, 0), COALESCE(u.quality_failed, 0),
                COALESCE(u.infra_failed, 0), COALESCE(u.decayed_score_milli, 1000)
         FROM skill_registry s
         LEFT JOIN skill_usage_rollup u ON u.skill_id = s.id
         WHERE s.bot_slug = ?1 AND s.name = ?2",
        params![bot_slug, skill_name],
        map_skill_row,
    )
    .optional()?
    .ok_or_else(|| KgError::NotFound(format!("skill '{skill_name}'")))
}

fn map_skill_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SkillRegistryRecord> {
    Ok(SkillRegistryRecord {
        id: r.get(0)?,
        bot_slug: r.get(1)?,
        name: r.get(2)?,
        description: r.get(3)?,
        state: r.get(4)?,
        confirm_intent: r.get(5)?,
        origin: r.get(6)?,
        protection_class: r.get(7)?,
        is_protected: r.get::<_, i64>(8)? != 0,
        has_live_refs: r.get::<_, i64>(9)? != 0,
        revision: r.get::<_, i64>(10)? as u32,
        content_sha256: r.get(11)?,
        quarantine_batch_id: r.get(12)?,
        quarantined_at: r.get(13)?,
        total_succeeded: r.get::<_, i64>(14)? as u32,
        quality_failed: r.get::<_, i64>(15)? as u32,
        infra_failed: r.get::<_, i64>(16)? as u32,
        decayed_score_milli: r.get::<_, i64>(17)? as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_fsm_protects_pinned_human_skills_and_ignores_infra_503() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-skill-rt4-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let skills_root = dir.join("skills");
        fs::create_dir_all(skills_root.join("release-ops")).unwrap();
        fs::write(
            skills_root.join("release-ops/SKILL.md"),
            "# release-ops\nTrack release checklists.\n",
        )
        .unwrap();
        fs::create_dir_all(skills_root.join("flaky-draft")).unwrap();
        fs::write(
            skills_root.join("flaky-draft/SKILL.md"),
            "# flaky-draft\nDraft helper.\n",
        )
        .unwrap();

        let db = KgDb::open_in_memory().unwrap();
        let _pinned = db
            .register_skill(
                "sec",
                "release-ops",
                "Pinned human release ops",
                SkillState::Active,
                ConfirmIntent::NoConfirm,
                SkillOrigin::HumanAuthored,
                "pinned",
                true,
                false,
                "abc",
                None,
            )
            .unwrap();
        let _auto = db
            .register_skill(
                "sec",
                "flaky-draft",
                "Unprotected auto skill",
                SkillState::Active,
                ConfirmIntent::NoConfirm,
                SkillOrigin::AutoLearned,
                "none",
                false,
                false,
                "def",
                None,
            )
            .unwrap();

        // 10 infra 503 failures + 365 idle days must keep BOTH skills Active!
        for _ in 0..10 {
            db.record_skill_outcome(
                "sec",
                "release-ops",
                false,
                Some(SkillFailureKind::Infra),
                0.8,
                100,
                50,
                200,
            )
            .unwrap();
            db.record_skill_outcome(
                "sec",
                "flaky-draft",
                false,
                Some(SkillFailureKind::Infra),
                0.8,
                100,
                50,
                200,
            )
            .unwrap();
        }
        assert_eq!(
            db.evaluate_skill_staleness("sec", "release-ops", 365)
                .unwrap(),
            SkillState::Active
        );
        // Note: idle_days=365 decays flaky-draft below threshold, so test infra-only at idle_days=0 first.
        let db2 = KgDb::open_in_memory().unwrap();
        let _auto2 = db2
            .register_skill(
                "sec",
                "flaky-draft",
                "Unprotected auto skill",
                SkillState::Active,
                ConfirmIntent::NoConfirm,
                SkillOrigin::AutoLearned,
                "none",
                false,
                false,
                "def",
                None,
            )
            .unwrap();
        for _ in 0..10 {
            db2.record_skill_outcome(
                "sec",
                "flaky-draft",
                false,
                Some(SkillFailureKind::Infra),
                0.8,
                100,
                50,
                200,
            )
            .unwrap();
        }
        assert_eq!(
            db2.evaluate_skill_staleness("sec", "flaky-draft", 0)
                .unwrap(),
            SkillState::Active
        );
        // 5 quality failures mark unprotected skill Stale.
        for _ in 0..5 {
            db2.record_skill_outcome(
                "sec",
                "flaky-draft",
                false,
                Some(SkillFailureKind::Quality),
                0.8,
                100,
                50,
                200,
            )
            .unwrap();
        }
        assert_eq!(
            db2.evaluate_skill_staleness("sec", "flaky-draft", 0)
                .unwrap(),
            SkillState::Stale
        );

        // Quarantine + 0600 manifest + tampered restore rejection + clean restore.
        let manifest = db2
            .quarantine_skill("sec", &skills_root, "flaky-draft", "quality_failures")
            .unwrap();
        assert!(!skills_root.join("flaky-draft").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let manifest_path = skills_root
                .join(".quarantine")
                .join(&manifest.batch_id)
                .join("manifest.json");
            let mode = fs::metadata(&manifest_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Restoring with clean hash succeeds.
        let restored = db2
            .restore_quarantined_skill("sec", &skills_root, &manifest.batch_id)
            .unwrap();
        assert_eq!(restored.skill_name, "flaky-draft");
        assert!(skills_root.join("flaky-draft").exists());

        // Inject executable script -> declarative-only restore guard rejects.
        let m2 = db2
            .quarantine_skill("sec", &skills_root, "flaky-draft", "recheck")
            .unwrap();
        let bad_script = skills_root
            .join(".quarantine")
            .join(&m2.batch_id)
            .join("flaky-draft")
            .join("run.sh");
        fs::write(&bad_script, "#!/bin/sh\necho evil\n").unwrap();
        assert!(matches!(
            db2.restore_quarantined_skill("sec", &skills_root, &m2.batch_id),
            Err(KgError::PolicyRejected(_))
        ));

        // HITL gate: approve/retire without owner_confirmed MUST fail.
        let _pend = db2
            .register_skill(
                "sec",
                "pending-skill",
                "Pending confirm",
                SkillState::NeedsConfirm,
                ConfirmIntent::PromoteToActive,
                SkillOrigin::AutoLearned,
                "none",
                false,
                false,
                "xyz",
                None,
            )
            .unwrap();
        assert!(db2
            .approve_skill_promote("sec", "pending-skill", false, true, 0, Some("xyz"))
            .is_err());
        assert_eq!(
            db2.approve_skill_promote("sec", "pending-skill", true, true, 0, Some("xyz"))
                .unwrap()
                .state,
            "active"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn h6_h8_m14_traversal_tamper_state_restore_protection_retire_and_idempotent_decay() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-skill-p2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let skills_root = base.join("skills");
        let memory_dir = base.join("memory");
        fs::create_dir_all(&skills_root).unwrap();
        fs::create_dir_all(&memory_dir).unwrap();
        fs::write(memory_dir.join("notes.md"), "do not move\n").unwrap();
        let db = KgDb::open_in_memory().unwrap();

        // H6: Path traversal on quarantine must fail.
        assert!(db
            .quarantine_skill("sec", &skills_root, "../memory", "evil")
            .is_err());
        assert!(memory_dir.exists());

        // H8 subcase 1: Drafted -> quarantine -> restore MUST remain Drafted (never Active / owner).
        let draft_dir = skills_root.join("draft-only");
        fs::create_dir_all(&draft_dir).unwrap();
        fs::write(draft_dir.join("SKILL.md"), "# draft-only\nBody.\n").unwrap();
        let (draft_hash, _) =
            verify_and_hash_declarative_skill_tree(&draft_dir, SkillOrigin::AutoLearned).unwrap();
        db.register_skill(
            "sec",
            "draft-only",
            "Draft skill",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            &draft_hash,
            None,
        )
        .unwrap();
        let mq = db
            .quarantine_skill("sec", &skills_root, "draft-only", "check")
            .unwrap();
        let _ = db
            .restore_quarantined_skill("sec", &skills_root, &mq.batch_id)
            .unwrap();
        let after_restore = db
            .list_skills(Some("sec"))
            .unwrap()
            .into_iter()
            .find(|s| s.name == "draft-only")
            .unwrap();
        assert_eq!(after_restore.state, "drafted");
        let last_actor: String = db
            .conn
            .query_row(
                "SELECT actor FROM skill_transitions WHERE skill_id = ?1 ORDER BY id DESC LIMIT 1",
                params![after_restore.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(last_actor, "owner");

        // H6: Manifest `skill_name: "../evil"` rejected AND simultaneous tree+manifest tamper rejected.
        let mq2 = db
            .quarantine_skill("sec", &skills_root, "draft-only", "tamper-test")
            .unwrap();
        let man_path = skills_root
            .join(".quarantine")
            .join(&mq2.batch_id)
            .join("manifest.json");
        let orig_man: QuarantineManifest =
            serde_json::from_slice(&fs::read(&man_path).unwrap()).unwrap();
        let mut trav_man = orig_man.clone();
        trav_man.skill_name = "../evil".to_string();
        fs::write(&man_path, serde_json::to_vec_pretty(&trav_man).unwrap()).unwrap();
        assert!(db
            .restore_quarantined_skill("sec", &skills_root, &mq2.batch_id)
            .is_err());

        let tampered_md = skills_root
            .join(".quarantine")
            .join(&mq2.batch_id)
            .join("draft-only")
            .join("SKILL.md");
        fs::write(&tampered_md, "# draft-only\nTAMPERED!\n").unwrap();
        let (tampered_hash, _) = verify_and_hash_declarative_skill_tree(
            tampered_md.parent().unwrap(),
            SkillOrigin::AutoLearned,
        )
        .unwrap();
        let mut both_man = orig_man;
        both_man.content_sha256 = tampered_hash;
        fs::write(&man_path, serde_json::to_vec_pretty(&both_man).unwrap()).unwrap();
        assert!(matches!(
            db.restore_quarantined_skill("sec", &skills_root, &mq2.batch_id),
            Err(KgError::Integrity(_))
        ));

        // H8 subcase 2: AutoLearned re-registration cannot overwrite/unprotect HumanAuthored.
        db.register_skill(
            "sec",
            "human-core",
            "Owner skill",
            SkillState::Active,
            ConfirmIntent::NoConfirm,
            SkillOrigin::HumanAuthored,
            "pinned",
            true,
            false,
            "hhh",
            None,
        )
        .unwrap();
        assert!(matches!(
            db.register_skill(
                "sec",
                "human-core",
                "Hijacked",
                SkillState::Active,
                ConfirmIntent::NoConfirm,
                SkillOrigin::AutoLearned,
                "none",
                false,
                false,
                "bad",
                None,
            ),
            Err(KgError::PolicyRejected(_))
        ));

        // H8 subcase 3: approve_skill_promote_from_dir fails closed on missing dir or post-eval modification.
        let app_dir = skills_root.join("eval-skill");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("SKILL.md"), "# eval-skill\nEvaluated.\n").unwrap();
        let (eval_hash, _) =
            verify_and_hash_declarative_skill_tree(&app_dir, SkillOrigin::AutoLearned).unwrap();
        db.register_skill(
            "sec",
            "eval-skill",
            "Eval skill",
            SkillState::NeedsConfirm,
            ConfirmIntent::PromoteToActive,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            &eval_hash,
            None,
        )
        .unwrap();
        assert!(db
            .approve_skill_promote_from_dir("sec", &skills_root, "missing-skill", true)
            .is_err());
        fs::write(
            app_dir.join("SKILL.md"),
            "# eval-skill\nMODIFIED AFTER EVAL!\n",
        )
        .unwrap();
        assert!(matches!(
            db.approve_skill_promote_from_dir("sec", &skills_root, "eval-skill", true),
            Err(KgError::Integrity(_))
        ));
        fs::write(app_dir.join("SKILL.md"), "# eval-skill\nEvaluated.\n").unwrap();
        assert_eq!(
            db.approve_skill_promote_from_dir("sec", &skills_root, "eval-skill", true)
                .unwrap()
                .state,
            "active"
        );

        // H8 subcase 4: retire_skill uses DB quarantined_at (ignores spoofed caller days).
        let ret_rec = db
            .register_skill(
                "sec",
                "retire-me",
                "Retire target",
                SkillState::NeedsConfirm,
                ConfirmIntent::PermanentRetire,
                SkillOrigin::AutoLearned,
                "none",
                false,
                false,
                "rrr",
                None,
            )
            .unwrap();
        assert!(db.retire_skill("sec", "retire-me", true).is_err()); // never quarantined
        let one_day_ago = (Utc::now() - chrono::Duration::days(1)).to_rfc3339();
        db.conn
            .execute(
                "UPDATE skill_registry SET quarantined_at = ?1 WHERE id = ?2",
                params![one_day_ago, ret_rec.id],
            )
            .unwrap();
        assert!(db.retire_skill("sec", "retire-me", true).is_err());
        let fifteen_days_ago = (Utc::now() - chrono::Duration::days(15)).to_rfc3339();
        db.conn
            .execute(
                "UPDATE skill_registry SET quarantined_at = ?1 WHERE id = ?2",
                params![fifteen_days_ago, ret_rec.id],
            )
            .unwrap();
        assert_eq!(
            db.retire_skill("sec", "retire-me", true).unwrap().state,
            "retired"
        );

        // M14: 14-day staleness decay is idempotent (no compounding on repeated calls).
        db.register_skill(
            "sec",
            "decay-test",
            "Decay skill",
            SkillState::Active,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "ddd",
            None,
        )
        .unwrap();
        for _ in 0..5 {
            let _ = db
                .evaluate_skill_staleness("sec", "decay-test", 14)
                .unwrap();
        }
        let dec = db
            .list_skills(Some("sec"))
            .unwrap()
            .into_iter()
            .find(|s| s.name == "decay-test")
            .unwrap();
        assert_eq!(dec.decayed_score_milli, 500);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r2_m5_tampered_quarantine_cannot_be_blessed_by_forget_scrub() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-skill-r2m5-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let skills_root = base.join("skills");
        let db = KgDb::open_in_memory().unwrap();
        let secret = "FORGET_SECRET_M5_7788";

        // 1. Tampered quarantine -> forget scrubs secret WITHOUT re-pinning attacker hash -> restore fails.
        let tampered_dir = skills_root.join("q-tamper");
        fs::create_dir_all(&tampered_dir).unwrap();
        fs::write(
            tampered_dir.join("SKILL.md"),
            format!("# q-tamper\nline with {secret}\nkeep me\n"),
        )
        .unwrap();
        db.register_skill(
            "sec",
            "q-tamper",
            "tamper test",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "t1",
            None,
        )
        .unwrap();
        let man_tamper = db
            .quarantine_skill("sec", &skills_root, "q-tamper", "test")
            .unwrap();
        let q_skill_md = skills_root
            .join(".quarantine")
            .join(&man_tamper.batch_id)
            .join("q-tamper")
            .join("SKILL.md");
        fs::write(
            &q_skill_md,
            format!("# q-tamper\nline with {secret}\nEVIL_ATTACKER_LINE\n"),
        )
        .unwrap();

        let scrubbed = db
            .scrub_quarantine_files_for_key("sec", &skills_root, secret)
            .unwrap();
        assert_eq!(scrubbed, 1);
        let after_scrub = fs::read_to_string(&q_skill_md).unwrap();
        assert!(!after_scrub.contains(secret));
        let restore_err = db.restore_quarantined_skill("sec", &skills_root, &man_tamper.batch_id);
        assert!(
            matches!(restore_err, Err(KgError::Integrity(_))),
            "tampered quarantine must remain rejected after forget scrub, got {restore_err:?}"
        );

        // 2. Untampered quarantine -> forget scrubs secret (including nested <skill>/manifest.json, R3-L1) AND re-pins -> restore succeeds in Drafted.
        let clean_dir = skills_root.join("q-clean");
        fs::create_dir_all(&clean_dir).unwrap();
        fs::write(
            clean_dir.join("SKILL.md"),
            format!("# q-clean\nline with {secret}\nkeep clean\n"),
        )
        .unwrap();
        fs::write(
            clean_dir.join("manifest.json"),
            format!("{{\"note\":\"nested {secret}\"}}\n"),
        )
        .unwrap();
        db.register_skill(
            "sec",
            "q-clean",
            "clean test",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "c1",
            None,
        )
        .unwrap();
        let man_clean = db
            .quarantine_skill("sec", &skills_root, "q-clean", "test")
            .unwrap();
        let _ = db
            .scrub_quarantine_files_for_key("sec", &skills_root, secret)
            .unwrap();
        let _ = db
            .restore_quarantined_skill("sec", &skills_root, &man_clean.batch_id)
            .unwrap();
        let restored_md = fs::read_to_string(skills_root.join("q-clean/SKILL.md")).unwrap();
        assert!(!restored_md.contains(secret));
        assert!(restored_md.contains("keep clean"));
        let restored_nested_manifest =
            fs::read_to_string(skills_root.join("q-clean/manifest.json")).unwrap();
        assert!(!restored_nested_manifest.contains(secret));
        assert!(restored_nested_manifest.contains("[forgotten]"));
        let rec = db
            .list_skills(Some("sec"))
            .unwrap()
            .into_iter()
            .find(|s| s.name == "q-clean")
            .unwrap();
        assert_eq!(rec.state, "drafted");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn l5_restore_quarantined_skill_is_crash_safe_on_db_lock() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-kg-l5-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let skills_root = base.join("skills");
        let skill_dir = skills_root.join("q-lock");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(skill_dir.join("SKILL.md"), "# q-lock\nhello\n").unwrap();

        let db_path = base.join("kg.db");
        let db = KgDb::open(&db_path).unwrap();
        db.register_skill(
            "sec",
            "q-lock",
            "lock test",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "c1",
            None,
        )
        .unwrap();
        let man = db
            .quarantine_skill("sec", &skills_root, "q-lock", "test")
            .unwrap();
        let q_root = skills_root.join(".quarantine").join(&man.batch_id);
        assert!(q_root.join("manifest.json").exists());
        assert!(q_root.join("q-lock").join("SKILL.md").exists());

        // Hold an EXCLUSIVE lock on a second connection so DB commit fails during restore.
        let blocker = rusqlite::Connection::open(&db_path).unwrap();
        blocker.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let err = db.restore_quarantined_skill("sec", &skills_root, &man.batch_id);
        assert!(err.is_err(), "expected restore to fail while DB locked");
        // Both manifest and skill directory must still reside in `.quarantine/`!
        assert!(q_root.join("manifest.json").exists());
        assert!(q_root.join("q-lock").join("SKILL.md").exists());
        assert!(!skills_root.join("q-lock").exists());

        let rec_locked = db
            .list_skills(Some("sec"))
            .unwrap()
            .into_iter()
            .find(|s| s.name == "q-lock")
            .unwrap();
        assert_eq!(rec_locked.state, "quarantined");

        // Release lock and confirm retry succeeds cleanly.
        blocker.execute_batch("ROLLBACK;").unwrap();
        drop(blocker);
        db.restore_quarantined_skill("sec", &skills_root, &man.batch_id)
            .unwrap();
        assert!(skills_root.join("q-lock").join("SKILL.md").exists());
        assert!(!q_root.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn quarantine_rejects_protected_live_refs_and_terminal_and_restores_drafted() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-kg-qguard-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let skills_root = base.join("skills");
        for name in ["q-prot", "q-live", "q-ret", "q-draft"] {
            let dir = skills_root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), format!("# {name}\nbody\n")).unwrap();
        }
        let db = KgDb::open(&base.join("kg.db")).unwrap();

        db.register_skill(
            "sec",
            "q-prot",
            "protected skill",
            SkillState::Active,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "pinned",
            true,
            false,
            "hp",
            None,
        )
        .unwrap();
        db.register_skill(
            "sec",
            "q-live",
            "live refs skill",
            SkillState::Active,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            true,
            "hl",
            None,
        )
        .unwrap();
        db.register_skill(
            "sec",
            "q-ret",
            "retired skill",
            SkillState::Retired,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "hr",
            None,
        )
        .unwrap();
        db.register_skill(
            "sec",
            "q-draft",
            "draft skill",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "hd",
            None,
        )
        .unwrap();

        for blocked in ["q-prot", "q-live", "q-ret"] {
            let err = db
                .quarantine_skill("sec", &skills_root, blocked, "should_block")
                .unwrap_err();
            assert!(
                matches!(err, KgError::PolicyRejected(_)),
                "expected PolicyRejected for {blocked}, got {err:?}"
            );
            assert!(
                skills_root.join(blocked).join("SKILL.md").exists(),
                "directory for {blocked} must remain untouched"
            );
        }
        assert!(
            !skills_root.join(".quarantine").exists(),
            "quarantine dir must not be created when rejected"
        );

        let man = db
            .quarantine_skill("sec", &skills_root, "q-draft", "cleanup")
            .unwrap();
        assert!(!skills_root.join("q-draft").exists());
        db.restore_quarantined_skill("sec", &skills_root, &man.batch_id)
            .unwrap();
        let rec = db
            .list_skills(Some("sec"))
            .unwrap()
            .into_iter()
            .find(|s| s.name == "q-draft")
            .unwrap();
        assert_eq!(rec.state, "drafted");

        let _ = fs::remove_dir_all(&base);
    }
}
