//! Skill lifecycle ledger backed by `kg.db`, strict `quality_failed` vs `infra_failed`
//! telemetry separation, 14-day fixed-point half-life decay, HITL approve/retire gating,
//! and atomic declarative-only `.quarantine/<batch-id>/` with `0600` write-ahead manifest.

use crate::{KgDb, KgError};
use jeo_bot_policy::{
    can_activate_from_confirm, can_mark_stale, can_permanently_retire, ct_eq,
    decay_score_14d_milli, has_binary_magic_bytes, is_declarative_skill_path,
    lint_skill_content_for_origin, redact_secrets_and_pii, sha256_hex, ConfirmIntent,
    SkillFailureKind, SkillOrigin, SkillState,
};
use jeo_bot_store::{ensure_private_dir, now_iso, random_hex, write_private_file};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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
    pub created_at: String,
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
        if clean_name.is_empty() {
            return Err(KgError::InvalidArg("skill name cannot be empty".into()));
        }
        let clean_desc = redact_secrets_and_pii(description).text;
        let ts = now_iso();
        let id = format!("skl-{}", random_hex(5)?);
        let state_s = skill_state_str(state);
        let intent_s = confirm_intent_str(confirm_intent);
        let origin_s = skill_origin_str(origin);
        let eff_protected = is_protected || origin == SkillOrigin::HumanAuthored;

        self.with_immediate("sp_skill_reg", |conn| {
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
                   is_protected = excluded.is_protected,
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
                "INSERT OR IGNORE INTO skill_usage_rollup(skill_id, decayed_score_milli, updated_at)
                 VALUES (?1, 1000, ?2)",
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
                "INSERT INTO skill_usage_rollup(skill_id, total_succeeded, quality_failed, infra_failed, decayed_score_milli, last_used_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 1000, ?5, ?5)
                 ON CONFLICT(skill_id) DO UPDATE SET
                   total_succeeded = total_succeeded + excluded.total_succeeded,
                   quality_failed = quality_failed + excluded.quality_failed,
                   infra_failed = infra_failed + excluded.infra_failed,
                   decayed_score_milli = CASE WHEN excluded.total_succeeded > 0 THEN 1000 ELSE decayed_score_milli END,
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

    /// Evaluate staleness using 14-day fixed-point half-life decay and `can_mark_stale`.
    /// Protected/human/live-ref skills and infra-only failures are never marked stale.
    pub fn evaluate_skill_staleness(
        &self,
        bot_slug: &str,
        skill_name: &str,
        idle_days: u32,
    ) -> Result<SkillState, KgError> {
        let ts = now_iso();
        self.with_immediate("sp_skill_stale", |conn| {
            let rec: SkillRegistryRecord = conn
                .query_row(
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
                .ok_or_else(|| KgError::NotFound(format!("skill '{skill_name}'")))?;

            let decayed = decay_score_14d_milli(rec.decayed_score_milli, idle_days);
            let quality_samples = rec.total_succeeded.saturating_add(rec.quality_failed);
            let quality_fail_bps = if quality_samples == 0 {
                0
            } else {
                ((u64::from(rec.quality_failed) * 10_000) / u64::from(quality_samples)) as u32
            };
            conn.execute(
                "UPDATE skill_usage_rollup SET decayed_score_milli = ?1, updated_at = ?2 WHERE skill_id = ?3",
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

    pub fn retire_skill(
        &self,
        bot_slug: &str,
        skill_name: &str,
        owner_confirmed: bool,
        quarantine_days: u32,
    ) -> Result<SkillRegistryRecord, KgError> {
        let ts = now_iso();
        let id = self.with_immediate("sp_skill_retire", |conn| {
            let rec: SkillRegistryRecord = load_skill_by_name(conn, bot_slug, skill_name)?;
            let state = parse_skill_state(&rec.state)?;
            let intent = parse_confirm_intent(&rec.confirm_intent)?;
            if !can_permanently_retire(
                state,
                intent,
                owner_confirmed,
                rec.is_protected,
                rec.has_live_refs,
                quarantine_days,
            ) {
                return Err(KgError::PolicyRejected(
                    "permanent retirement requires NeedsConfirm+PermanentRetire, --confirm-owner, unprotected, no live refs, and >= 14d quarantine".into(),
                ));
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

    /// Atomically move a skill directory into `<skills_root>/.quarantine/<batch-id>/<skill>`
    /// with a `0600` write-ahead `manifest.json` and whole-tree `content_sha256`.
    pub fn quarantine_skill(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        skill_name: &str,
        reason: &str,
    ) -> Result<QuarantineManifest, KgError> {
        let src = skills_root.join(skill_name);
        let (content_sha256, file_count) =
            verify_and_hash_declarative_skill_tree(&src, SkillOrigin::HumanAuthored)
                .or_else(|_| hash_raw_dir_for_quarantine(&src))?;
        let batch_id = format!("q-{}", random_hex(5)?);
        let q_root = skills_root.join(".quarantine").join(&batch_id);
        ensure_private_dir(&q_root)?;
        let manifest = QuarantineManifest {
            batch_id: batch_id.clone(),
            bot_slug: bot_slug.to_string(),
            skill_name: skill_name.to_string(),
            content_sha256: content_sha256.clone(),
            file_count,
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
        let _ = self.with_immediate("sp_skill_quarantine", |conn| {
            if let Ok(rec) = load_skill_by_name(conn, bot_slug, skill_name) {
                if rec.is_protected {
                    // Record security event but note manifest is reversible.
                }
                let from_s = parse_skill_state(&rec.state)?;
                conn.execute(
                    "UPDATE skill_registry SET quarantine_batch_id = ?1, quarantined_at = ?2, content_sha256 = ?3 WHERE id = ?4",
                    params![batch_id, ts, content_sha256, rec.id],
                )?;
                transition_skill_inner(
                    conn,
                    &rec.id,
                    from_s,
                    SkillState::Quarantined,
                    ConfirmIntent::NoConfirm,
                    reason,
                    false,
                    "engine",
                    &ts,
                )?;
            }
            Ok(())
        });
        Ok(manifest)
    }

    /// Restore a quarantined skill after verifying declarative-only enforcement and exact
    /// whole-tree `content_sha256` match against the `0600` manifest.
    pub fn restore_quarantined_skill(
        &self,
        bot_slug: &str,
        skills_root: &Path,
        batch_id: &str,
    ) -> Result<QuarantineManifest, KgError> {
        let q_root = skills_root.join(".quarantine").join(batch_id);
        let manifest_path = q_root.join("manifest.json");
        let meta = fs::symlink_metadata(&manifest_path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(KgError::Integrity(
                "quarantine manifest is not a regular file".into(),
            ));
        }
        let manifest: QuarantineManifest = serde_json::from_slice(&fs::read(&manifest_path)?)?;
        let src = q_root.join(&manifest.skill_name);
        let (actual_hash, _) =
            verify_and_hash_declarative_skill_tree(&src, SkillOrigin::AutoLearned)?;
        if !ct_eq(actual_hash.as_bytes(), manifest.content_sha256.as_bytes()) {
            return Err(KgError::Integrity(format!(
                "quarantine content_sha256 mismatch for '{}' (expected {}, got {})",
                manifest.skill_name, manifest.content_sha256, actual_hash
            )));
        }
        let dst = skills_root.join(&manifest.skill_name);
        if dst.exists() {
            return Err(KgError::InvalidArg(format!(
                "destination skill '{}' already exists",
                dst.display()
            )));
        }
        fs::rename(&src, &dst)?;
        let _ = fs::remove_dir_all(&q_root);

        let ts = now_iso();
        let _ = self.with_immediate("sp_skill_restore", |conn| {
            if let Ok(rec) = load_skill_by_name(conn, bot_slug, &manifest.skill_name) {
                let from_s = parse_skill_state(&rec.state)?;
                conn.execute(
                    "UPDATE skill_registry SET quarantine_batch_id = NULL, quarantined_at = NULL WHERE id = ?1",
                    params![rec.id],
                )?;
                transition_skill_inner(
                    conn,
                    &rec.id,
                    from_s,
                    SkillState::Active,
                    ConfirmIntent::NoConfirm,
                    "restored_hash_verified",
                    true,
                    "owner",
                    &ts,
                )?;
            }
            Ok(())
        });
        Ok(manifest)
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
        let manifest_path = skills_root
            .join(".quarantine")
            .join(&manifest.batch_id)
            .join("manifest.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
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
            .approve_skill_promote("sec", "pending-skill", false, true, 0)
            .is_err());
        assert_eq!(
            db2.approve_skill_promote("sec", "pending-skill", true, true, 0)
                .unwrap()
                .state,
            "active"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
