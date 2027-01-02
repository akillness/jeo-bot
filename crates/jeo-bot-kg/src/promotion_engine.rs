//! 5-layer `OntologyPromotionGate` execution engine promoting verified `shareable_domain`
//! facts from individual bots into the read-only `__central__` temporal ontology with
//! canonical merge, Horn/RDFS conservative check, drift-halted Ring-16 rollback,
//! Zep/Graphiti bitemporal supersession, and SHA-256 audit receipts.

use crate::ontology::{check_conservative_extension, ConservativeVerdict};
use crate::vectors::{OfflineDeterministicHash, HASH_NGRAM_MODEL_ID};
use crate::{KgDb, KgError};
use jeo_bot_policy::{
    redact_and_collapse_single_line, sha256_hex, MemorySensitivity, OntologyPromotionGate,
    PromotionCandidate, PromotionGateVerdict, ProvenanceTier, RESERVED_CENTRAL_BOT_SLUG,
};
use jeo_bot_store::{normalize_memory_fact, now_iso, random_hex};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CentralPromotionRequest {
    pub canonical_name: String,
    pub summary: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub sensitivity: MemorySensitivity,
    pub provenance_tier: ProvenanceTier,
    pub source_bot_slugs: Vec<String>,
    pub source_session_count: u32,
    pub confidence_bps: u32,
    #[serde(default)]
    pub effective_at: Option<String>,
    #[serde(default)]
    pub schema_type_name: Option<String>,
    #[serde(default)]
    pub parent_type_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CentralPromotionResult {
    pub approved: bool,
    pub verdict: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub central_entity_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_entity_id: Option<String>,
    pub promotion_log_id: String,
    pub receipt_sha256: String,
}

#[allow(clippy::too_many_arguments)]
fn compute_promotion_receipt(
    central_id: &str,
    norm_name: &str,
    summary: &str,
    source_bots: &[String],
    sessions: u32,
    verdict: &str,
    superseded: Option<&str>,
    created_at: &str,
) -> String {
    let payload = json!({
        "central_entity_id": central_id,
        "normalized_name": norm_name,
        "summary_sha256": sha256_hex(summary.as_bytes()),
        "source_bots": source_bots,
        "source_session_count": sessions,
        "verdict": verdict,
        "superseded_entity_id": superseded,
        "created_at": created_at,
    });
    sha256_hex(payload.to_string().as_bytes())
}

impl KgDb {
    /// Promote a candidate domain fact into `__central__` through all 5 layers of
    /// `OntologyPromotionGate`. Always writes a `central_promotion_log` receipt
    /// (both approvals and rejections) for auditability.
    pub fn promote_to_central(
        &self,
        req: &CentralPromotionRequest,
    ) -> Result<CentralPromotionResult, KgError> {
        let clean_name: String = redact_and_collapse_single_line(&req.canonical_name)
            .chars()
            .take(160)
            .collect();
        let norm_name = normalize_memory_fact(&clean_name);
        if norm_name.is_empty() {
            return Err(KgError::InvalidArg(
                "canonical_name cannot be empty".to_string(),
            ));
        }
        let clean_summary: String = req.summary.trim().chars().take(1024).collect();
        let clean_aliases: Vec<String> = req
            .aliases
            .iter()
            .map(|a| redact_and_collapse_single_line(a))
            .filter(|a| !a.is_empty())
            .collect();
        let mut unique_bots = BTreeSet::new();
        for b in &req.source_bot_slugs {
            let trimmed = b.trim();
            if !trimmed.is_empty() && trimmed != RESERVED_CENTRAL_BOT_SLUG {
                unique_bots.insert(trimmed.to_string());
            }
        }
        let bots_vec: Vec<String> = unique_bots.into_iter().collect();
        let bots_json = serde_json::to_string(&bots_vec)?;
        let ts = now_iso();
        let log_id = format!("promo_{}", random_hex(8)?);

        // Reject if tombstoned in __central__.
        if self.contains_active_tombstone(RESERVED_CENTRAL_BOT_SLUG, &clean_name)?
            || self.contains_active_tombstone(RESERVED_CENTRAL_BOT_SLUG, &clean_summary)?
        {
            let receipt = compute_promotion_receipt(
                "",
                &norm_name,
                &clean_summary,
                &bots_vec,
                req.source_session_count,
                "rejected_privacy",
                None,
                &ts,
            );
            self.conn.execute(
                "INSERT INTO central_promotion_log(
                    id, central_entity_id, source_bot_slugs_json, source_session_count,
                    provenance_tier, confidence_bps, schema_check_verdict,
                    superseded_entity_id, receipt_sha256, created_at
                 ) VALUES (?1, '', ?2, ?3, ?4, ?5, 'rejected_privacy', NULL, ?6, ?7)",
                params![
                    log_id,
                    bots_json,
                    req.source_session_count as i64,
                    req.provenance_tier.as_str(),
                    req.confidence_bps as i64,
                    receipt,
                    ts
                ],
            )?;
            return Ok(CentralPromotionResult {
                approved: false,
                verdict: "rejected_privacy".to_string(),
                reason: "fact is tombstoned in __central__".to_string(),
                central_entity_id: None,
                superseded_entity_id: None,
                promotion_log_id: log_id,
                receipt_sha256: receipt,
            });
        }

        // Layer 3 pre-check: inspect live `__central__` ontology_types hierarchy and run
        // conservative Horn/RDFS extension check when a schema type relation is proposed.
        let mut schema_ok = true;
        let mut schema_verdict = "conservative_ok";
        let mut schema_reason: Option<String> = None;
        let child_type_req = req
            .schema_type_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let parent_type_req = req
            .parent_type_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let (Some(child_t), Some(parent_t)) = (child_type_req, parent_type_req) {
            if child_t.eq_ignore_ascii_case(parent_t) {
                schema_ok = false;
                schema_verdict = "rejected_cycle";
                schema_reason = Some(format!("self-cycle rejected for type '{child_t}'"));
            } else {
                let current_snap = self.current_ontology_snapshot(RESERVED_CENTRAL_BOT_SLUG)?;
                let mut id_to_name = std::collections::BTreeMap::new();
                let mut query_types = BTreeSet::new();
                for t in &current_snap.types {
                    if t.status != "deprecated" {
                        id_to_name.insert(t.id.as_str(), t.name.clone());
                        query_types.insert(t.name.clone());
                    }
                }
                let mut base_sub = Vec::new();
                for t in &current_snap.types {
                    if t.status != "deprecated" {
                        if let Some(ref pid) = t.parent_type_id {
                            if let Some(pname) = id_to_name.get(pid.as_str()) {
                                base_sub.push((t.name.clone(), pname.clone()));
                            }
                        }
                    }
                }
                let mut ext_sub = base_sub.clone();
                let pair = (child_t.to_string(), parent_t.to_string());
                if !ext_sub.contains(&pair) {
                    ext_sub.push(pair);
                }
                let cv = check_conservative_extension(&[], &[], &base_sub, &ext_sub, &query_types);
                if !matches!(cv, ConservativeVerdict::Conservative) {
                    schema_ok = false;
                    schema_verdict = "rejected_cycle";
                    schema_reason = Some(format!(
                        "schema extension rejected ({}): {child_t} -> {parent_t}",
                        cv.as_str()
                    ));
                }
            }
        }

        // Layers 1-3: pure deterministic 5-layer gate check.
        let candidate = PromotionCandidate {
            canonical_name: &clean_name,
            summary: &clean_summary,
            aliases: &clean_aliases,
            sensitivity: req.sensitivity,
            provenance_tier: req.provenance_tier,
            source_session_count: req.source_session_count,
            source_bot_count: bots_vec.len() as u32,
            confidence_bps: req.confidence_bps,
            schema_ok,
        };
        let decision = OntologyPromotionGate::evaluate(&candidate);
        if !decision.approved {
            let log_verdict =
                if !schema_ok && decision.verdict == PromotionGateVerdict::RejectSchema {
                    schema_verdict
                } else {
                    decision.verdict.as_str()
                };
            let fail_reason = schema_reason
                .filter(|_| !schema_ok && decision.verdict == PromotionGateVerdict::RejectSchema)
                .unwrap_or(decision.reason);
            let receipt = compute_promotion_receipt(
                "",
                &norm_name,
                &clean_summary,
                &bots_vec,
                req.source_session_count,
                log_verdict,
                None,
                &ts,
            );
            self.conn.execute(
                "INSERT INTO central_promotion_log(
                    id, central_entity_id, source_bot_slugs_json, source_session_count,
                    provenance_tier, confidence_bps, schema_check_verdict,
                    superseded_entity_id, receipt_sha256, created_at
                 ) VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8)",
                params![
                    log_id,
                    bots_json,
                    req.source_session_count as i64,
                    req.provenance_tier.as_str(),
                    req.confidence_bps as i64,
                    log_verdict,
                    receipt,
                    ts
                ],
            )?;
            return Ok(CentralPromotionResult {
                approved: false,
                verdict: log_verdict.to_string(),
                reason: fail_reason,
                central_entity_id: None,
                superseded_entity_id: None,
                promotion_log_id: log_id,
                receipt_sha256: receipt,
            });
        }

        // Layer 5 pre-flight drift gate: halt promotions and roll back to latest verified Ring-16
        // snapshot if `__central__` ontology drift has exceeded thresholds (mirrors ontology.rs
        // by skipping drift halt on the untouched `v1-bootstrap` baseline).
        let drift_ov = self.ontology_drift_overview(RESERVED_CENTRAL_BOT_SLUG)?;
        let bootstrap_only = drift_ov
            .snapshots
            .first()
            .is_some_and(|s| s.label == "v1-bootstrap");
        if drift_ov.drift_halted && !bootstrap_only {
            for snap in &drift_ov.snapshots {
                if self
                    .rollback_ontology(RESERVED_CENTRAL_BOT_SLUG, snap.version)
                    .is_ok()
                {
                    break;
                }
            }
            let receipt = compute_promotion_receipt(
                "",
                &norm_name,
                &clean_summary,
                &bots_vec,
                req.source_session_count,
                "rejected_drift",
                None,
                &ts,
            );
            self.conn.execute(
                "INSERT INTO central_promotion_log(
                    id, central_entity_id, source_bot_slugs_json, source_session_count,
                    provenance_tier, confidence_bps, schema_check_verdict,
                    superseded_entity_id, receipt_sha256, created_at
                 ) VALUES (?1, '', ?2, ?3, ?4, ?5, 'rejected_drift', NULL, ?6, ?7)",
                params![
                    log_id,
                    bots_json,
                    req.source_session_count as i64,
                    req.provenance_tier.as_str(),
                    req.confidence_bps as i64,
                    receipt,
                    ts
                ],
            )?;
            return Ok(CentralPromotionResult {
                approved: false,
                verdict: "rejected_drift".to_string(),
                reason: format!(
                    "central ontology drift halted ({:.3} > {:.3}); rolled back to latest snapshot",
                    drift_ov.drift_score, drift_ov.drift_threshold
                ),
                central_entity_id: None,
                superseded_entity_id: None,
                promotion_log_id: log_id,
                receipt_sha256: receipt,
            });
        }

        // Layer 3 & 4: ensure bootstrap ontology for __central__, register/validate any requested
        // schema type hierarchy through 3-color DFS cycle & depth guards, supersede prior active
        // entity (Zep/Graphiti bitemporal), insert new active row, link source bots'
        // `canonical_central_id`, and write Layer 5 audit receipt.
        let (_onto_ver, central_type_id, _pred_id) =
            self.ensure_bootstrap_ontology(RESERVED_CENTRAL_BOT_SLUG)?;
        let mut resolved_type_id = central_type_id.clone();
        if let Some(child_t) = child_type_req {
            let current_snap = self.current_ontology_snapshot(RESERVED_CENTRAL_BOT_SLUG)?;
            let parent_id_opt = if let Some(parent_t) = parent_type_req {
                if let Some(found) = current_snap
                    .types
                    .iter()
                    .find(|t| t.status != "deprecated" && t.name.eq_ignore_ascii_case(parent_t))
                {
                    Some(found.id.clone())
                } else {
                    match self.add_ontology_type(RESERVED_CENTRAL_BOT_SLUG, parent_t, None, &[]) {
                        Ok(pid) => Some(pid),
                        Err(KgError::CycleDetected(d))
                        | Err(KgError::DepthExceeded { detail: d, .. }) => {
                            let receipt = compute_promotion_receipt(
                                "",
                                &norm_name,
                                &clean_summary,
                                &bots_vec,
                                req.source_session_count,
                                "rejected_cycle",
                                None,
                                &ts,
                            );
                            self.conn.execute(
                                "INSERT INTO central_promotion_log(
                                    id, central_entity_id, source_bot_slugs_json, source_session_count,
                                    provenance_tier, confidence_bps, schema_check_verdict,
                                    superseded_entity_id, receipt_sha256, created_at
                                 ) VALUES (?1, '', ?2, ?3, ?4, ?5, 'rejected_cycle', NULL, ?6, ?7)",
                                params![
                                    log_id,
                                    bots_json,
                                    req.source_session_count as i64,
                                    req.provenance_tier.as_str(),
                                    req.confidence_bps as i64,
                                    receipt,
                                    ts
                                ],
                            )?;
                            return Ok(CentralPromotionResult {
                                approved: false,
                                verdict: "rejected_cycle".to_string(),
                                reason: d,
                                central_entity_id: None,
                                superseded_entity_id: None,
                                promotion_log_id: log_id,
                                receipt_sha256: receipt,
                            });
                        }
                        Err(e) => return Err(e),
                    }
                }
            } else {
                None
            };

            let existing_child = current_snap
                .types
                .iter()
                .find(|t| t.status != "deprecated" && t.name.eq_ignore_ascii_case(child_t));
            let type_res = if let Some(child) = existing_child {
                if let Some(ref pid) = parent_id_opt {
                    if child.parent_type_id.as_deref() != Some(pid.as_str()) {
                        self.set_type_parent(RESERVED_CENTRAL_BOT_SLUG, &child.id, Some(pid))
                            .map(|()| child.id.clone())
                    } else {
                        Ok(child.id.clone())
                    }
                } else {
                    Ok(child.id.clone())
                }
            } else {
                self.add_ontology_type(
                    RESERVED_CENTRAL_BOT_SLUG,
                    child_t,
                    parent_id_opt.as_deref(),
                    &[],
                )
            };
            match type_res {
                Ok(tid) => resolved_type_id = tid,
                Err(KgError::CycleDetected(d)) | Err(KgError::DepthExceeded { detail: d, .. }) => {
                    let receipt = compute_promotion_receipt(
                        "",
                        &norm_name,
                        &clean_summary,
                        &bots_vec,
                        req.source_session_count,
                        "rejected_cycle",
                        None,
                        &ts,
                    );
                    self.conn.execute(
                        "INSERT INTO central_promotion_log(
                            id, central_entity_id, source_bot_slugs_json, source_session_count,
                            provenance_tier, confidence_bps, schema_check_verdict,
                            superseded_entity_id, receipt_sha256, created_at
                         ) VALUES (?1, '', ?2, ?3, ?4, ?5, 'rejected_cycle', NULL, ?6, ?7)",
                        params![
                            log_id,
                            bots_json,
                            req.source_session_count as i64,
                            req.provenance_tier.as_str(),
                            req.confidence_bps as i64,
                            receipt,
                            ts
                        ],
                    )?;
                    return Ok(CentralPromotionResult {
                        approved: false,
                        verdict: "rejected_cycle".to_string(),
                        reason: d,
                        central_entity_id: None,
                        superseded_entity_id: None,
                        promotion_log_id: log_id,
                        receipt_sha256: receipt,
                    });
                }
                Err(e) => return Err(e),
            }
        }

        let eff_ts = req
            .effective_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| ts.clone());
        let mut candidate_norms = BTreeSet::new();
        candidate_norms.insert(norm_name.clone());
        for a in &clean_aliases {
            let na = normalize_memory_fact(a);
            if !na.is_empty() {
                candidate_norms.insert(na);
            }
        }
        let confidence = f64::from(req.confidence_bps.min(10_000)) / 10_000.0;

        let (central_id, superseded_id, receipt) = self.with_immediate("sp_central_promote", |conn| {
            let exact: Option<(String, String, String, String, String)> = conn
                .query_row(
                    "SELECT id, canonical_name, normalized_name, aliases_json, summary FROM kg_entities
                     WHERE bot_slug = ?1 AND normalized_name = ?2
                       AND tombstoned_at IS NULL AND canonical_redirect_id IS NULL
                       AND valid_until IS NULL",
                    params![RESERVED_CENTRAL_BOT_SLUG, norm_name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;

            let existing = if exact.is_some() {
                exact
            } else {
                let mut stmt = conn.prepare(
                    "SELECT id, canonical_name, normalized_name, aliases_json, summary FROM kg_entities
                     WHERE bot_slug = ?1
                       AND tombstoned_at IS NULL AND canonical_redirect_id IS NULL
                       AND valid_until IS NULL",
                )?;
                let rows = stmt.query_map(params![RESERVED_CENTRAL_BOT_SLUG], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })?;
                let mut matched = None;
                for row in rows {
                    let item = row?;
                    if candidate_norms.contains(&item.2) {
                        matched = Some(item);
                        break;
                    }
                    let existing_aliases: Vec<String> =
                        serde_json::from_str(&item.3).unwrap_or_default();
                    if existing_aliases
                        .iter()
                        .any(|a| candidate_norms.contains(&normalize_memory_fact(a)))
                    {
                        matched = Some(item);
                        break;
                    }
                }
                matched
            };

            if let Some((ref eid, _, ref existing_norm, _, ref existing_summary)) = existing {
                if existing_summary.trim() == clean_summary.trim() {
                    let receipt = compute_promotion_receipt(
                        eid,
                        existing_norm,
                        &clean_summary,
                        &bots_vec,
                        req.source_session_count,
                        "conservative_ok",
                        None,
                        &ts,
                    );
                    conn.execute(
                        "INSERT INTO central_promotion_log(
                            id, central_entity_id, source_bot_slugs_json, source_session_count,
                            provenance_tier, confidence_bps, schema_check_verdict,
                            superseded_entity_id, receipt_sha256, created_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'conservative_ok', NULL, ?7, ?8)",
                        params![
                            log_id,
                            eid,
                            bots_json,
                            req.source_session_count as i64,
                            req.provenance_tier.as_str(),
                            req.confidence_bps as i64,
                            receipt,
                            ts
                        ],
                    )?;
                    return Ok((eid.clone(), None, receipt));
                }
            }

            let mut merged_aliases = BTreeSet::new();
            for a in &clean_aliases {
                merged_aliases.insert(a.clone());
            }
            let mut match_norms = BTreeSet::new();
            match_norms.insert(norm_name.clone());
            if let Some((_, ref old_cname, ref old_norm, ref old_aliases_json, _)) = existing {
                match_norms.insert(old_norm.clone());
                if old_norm != &norm_name {
                    merged_aliases.insert(old_cname.clone());
                }
                let old_aliases: Vec<String> =
                    serde_json::from_str(old_aliases_json).unwrap_or_default();
                for a in old_aliases {
                    if !a.trim().is_empty() {
                        merged_aliases.insert(a);
                    }
                }
            }
            let aliases_vec: Vec<String> = merged_aliases.into_iter().collect();
            let aliases_json = serde_json::to_string(&aliases_vec)?;
            let aliases_text = aliases_vec.join(" ");

            let new_id = format!("cent-{}", random_hex(6)?);
            let superseded = existing.map(|(old_id, _, _, _, _)| old_id);
            if let Some(ref old_id) = superseded {
                conn.execute(
                    "UPDATE kg_entities
                     SET valid_until = ?1, superseded_by = ?2, updated_at = ?3
                     WHERE id = ?4",
                    params![eff_ts, new_id, ts, old_id],
                )?;
            }

            conn.execute(
                "INSERT INTO kg_entities(
                    id, bot_slug, canonical_name, normalized_name, entity_type_id,
                    aliases_json, aliases_text, summary, attributes_json, confidence,
                    salience, access_count, provenance_tier, valid_from, valid_until,
                    superseded_by, sensitivity, canonical_central_id, created_at, updated_at, last_accessed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}', ?9, 1.0, 1, ?10, ?11, NULL, NULL, 'shareable_domain', ?1, ?12, ?12, ?12)",
                params![
                    new_id,
                    RESERVED_CENTRAL_BOT_SLUG,
                    clean_name,
                    norm_name,
                    resolved_type_id,
                    aliases_json,
                    aliases_text,
                    clean_summary,
                    confidence,
                    req.provenance_tier.as_str(),
                    eff_ts,
                    ts
                ],
            )?;

            // Back-link source bots' entities to the canonical central ID.
            for src_bot in &bots_vec {
                for mn in &match_norms {
                    conn.execute(
                        "UPDATE kg_entities
                         SET canonical_central_id = ?1, updated_at = ?2
                         WHERE bot_slug = ?3 AND normalized_name = ?4 AND valid_until IS NULL",
                        params![new_id, ts, src_bot, mn],
                    )?;
                }
            }

            let receipt = compute_promotion_receipt(
                &new_id,
                &norm_name,
                &clean_summary,
                &bots_vec,
                req.source_session_count,
                "conservative_ok",
                superseded.as_deref(),
                &ts,
            );
            conn.execute(
                "INSERT INTO central_promotion_log(
                    id, central_entity_id, source_bot_slugs_json, source_session_count,
                    provenance_tier, confidence_bps, schema_check_verdict,
                    superseded_entity_id, receipt_sha256, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'conservative_ok', ?7, ?8, ?9)",
                params![
                    log_id,
                    new_id,
                    bots_json,
                    req.source_session_count as i64,
                    req.provenance_tier.as_str(),
                    req.confidence_bps as i64,
                    superseded,
                    receipt,
                    ts
                ],
            )?;
            Ok((new_id, superseded, receipt))
        })?;

        // Best-effort offline vector indexing for __central__ similarity queries.
        let embedder = OfflineDeterministicHash::new();
        let vec = embedder.embed_sync(&format!("{clean_name}: {clean_summary}"));
        let _ = self.upsert_vector(
            "entity",
            &central_id,
            RESERVED_CENTRAL_BOT_SLUG,
            HASH_NGRAM_MODEL_ID,
            &vec,
            &sha256_hex(clean_summary.as_bytes()),
        );

        Ok(CentralPromotionResult {
            approved: true,
            verdict: "conservative_ok".to_string(),
            reason: if superseded_id.is_some() {
                "promoted_and_superseded_previous".to_string()
            } else {
                "promoted_to_central".to_string()
            },
            central_entity_id: Some(central_id),
            superseded_entity_id: superseded_id,
            promotion_log_id: log_id,
            receipt_sha256: receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory_blocks::{Mem0DistillOp, Mem0DistillRequest};
    use crate::KG_SCHEMA_VERSION;

    #[test]
    fn lossless_kg_v1_to_v2_migration_preserves_existing_data() {
        let dir = std::env::temp_dir().join(format!("jeobts-kg-v1-v2-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("kg.db");
        {
            let kg = KgDb::open(&db_path).unwrap();
            let (_v, t_id, _p_id) = kg.ensure_bootstrap_ontology("alpha").unwrap();
            kg.upsert_entity(
                "alpha",
                "keep-entity",
                &t_id,
                "pre-existing v1 entity summary",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                None,
            )
            .unwrap();
            kg.record_tombstone("alpha", "old-secret-fact").unwrap();
            kg.conn
                .execute_batch(
                    "DROP TABLE IF EXISTS central_promotion_log;
                     DROP TABLE IF EXISTS bot_memory_blocks;
                     PRAGMA user_version = 1;",
                )
                .unwrap();
        }
        let reopened = KgDb::open(&db_path).unwrap();
        let ver: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, KG_SCHEMA_VERSION);
        assert_eq!(KG_SCHEMA_VERSION, 2);
        let kept: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_entities WHERE bot_slug = 'alpha' AND canonical_name = 'keep-entity'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        assert!(reopened.is_tombstoned("alpha", "old-secret-fact").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cross_bot_canary_leakage_and_owner_prefs_forced_private_only() {
        let kg = KgDb::open_in_memory().unwrap();
        let blk = kg
            .memory_block_replace(
                "alpha",
                "owner_prefs_local",
                "Owner prefers dark coffee and private-canary-9988.",
                Some(MemorySensitivity::ShareableDomain),
                None,
            )
            .unwrap();
        assert_eq!(blk.sensitivity, "private_only");

        let promo = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "owner-note".into(),
                summary: "private-canary-9988 personal note".into(),
                aliases: vec![],
                sensitivity: MemorySensitivity::PrivateOnly,
                provenance_tier: ProvenanceTier::UserDirect,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 5,
                confidence_bps: 9900,
                effective_at: None,
                schema_type_name: None,
                parent_type_name: None,
            })
            .unwrap();
        assert!(!promo.approved);
        assert_eq!(promo.verdict, "rejected_privacy");

        let bot_b_central = kg
            .pack_central_context_for_prompt("private-canary-9988", 1024)
            .unwrap();
        assert!(!bot_b_central.contains("private-canary-9988"));
        let bot_b_blocks = kg.pack_memory_blocks_for_prompt("beta", 1024).unwrap();
        assert!(!bot_b_blocks.contains("private-canary-9988"));
    }

    #[test]
    fn mem0_distill_and_bitemporal_central_supersession_and_forget() {
        let kg = KgDb::open_in_memory().unwrap();

        // Mem0: Add -> Noop -> Update -> Delete
        let r1 = kg
            .distill_episodic_fact(&Mem0DistillRequest {
                bot_slug: "alpha".into(),
                canonical_name: "project-stack".into(),
                summary: "Backend runs on Python Flask.".into(),
                aliases: vec!["stack".into()],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                confidence_bps: 9000,
                retract: false,
                effective_at: Some("2026-01-10T00:00:00Z".into()),
            })
            .unwrap();
        assert_eq!(r1.op, Mem0DistillOp::Add);

        let r_dup = kg
            .distill_episodic_fact(&Mem0DistillRequest {
                bot_slug: "alpha".into(),
                canonical_name: "project-stack".into(),
                summary: "Backend runs on Python Flask.".into(),
                aliases: vec![],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                confidence_bps: 9000,
                retract: false,
                effective_at: Some("2026-01-11T00:00:00Z".into()),
            })
            .unwrap();
        assert_eq!(r_dup.op, Mem0DistillOp::Noop);

        let r_upd = kg
            .distill_episodic_fact(&Mem0DistillRequest {
                bot_slug: "alpha".into(),
                canonical_name: "project-stack".into(),
                summary: "Backend migrated to Rust SQLite WAL.".into(),
                aliases: vec!["stack".into()],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                confidence_bps: 9200,
                retract: false,
                effective_at: Some("2026-02-01T00:00:00Z".into()),
            })
            .unwrap();
        assert_eq!(r_upd.op, Mem0DistillOp::Update);
        assert_eq!(r_upd.superseded_entity_id, r1.entity_id);

        // Central promotion & bitemporal supersession.
        let p1 = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "jeobts-runtime-stack".into(),
                summary: "Runtime stack uses Node Express v4.".into(),
                aliases: vec!["runtime-stack".into()],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 2,
                confidence_bps: 9000,
                effective_at: Some("2026-03-01T00:00:00Z".into()),
                schema_type_name: None,
                parent_type_name: None,
            })
            .unwrap();
        assert!(p1.approved);

        let p2 = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "jeobts-runtime-stack".into(),
                summary: "Runtime stack migrated to pure Rust std TCP.".into(),
                aliases: vec!["runtime-stack".into()],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::UserDirect,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 3,
                confidence_bps: 9500,
                effective_at: Some("2026-06-01T00:00:00Z".into()),
                schema_type_name: None,
                parent_type_name: None,
            })
            .unwrap();
        assert!(p2.approved);
        assert_eq!(p2.superseded_entity_id, p1.central_entity_id);

        // Default central query returns ONLY the active new fact.
        let current = kg
            .query_central_ontology(Some("jeobts-runtime-stack"), None, 10)
            .unwrap();
        assert_eq!(current.len(), 1);
        assert!(current[0].summary.contains("pure Rust std TCP"));

        // Historical as_of returns ONLY the superseded old fact.
        let past = kg
            .query_central_ontology(
                Some("jeobts-runtime-stack"),
                Some("2026-04-01T00:00:00Z"),
                10,
            )
            .unwrap();
        assert_eq!(past.len(), 1);
        assert!(past[0].summary.contains("Node Express v4"));

        // Atomic forget removes central entity, promotion log, and bot memory block!
        kg.memory_block_replace(
            "alpha",
            "active_projects",
            "jeobts-runtime-stack uses pure Rust std TCP",
            Some(MemorySensitivity::ShareableDomain),
            None,
        )
        .unwrap();
        let fg = kg
            .forget_by_normalized_key("alpha", "jeobts-runtime-stack")
            .unwrap();
        assert!(fg.central_entities_deleted >= 1);
        assert!(fg.promotion_logs_deleted >= 1);
        assert!(fg.memory_blocks_scrubbed >= 1);
        assert!(kg
            .query_central_ontology(Some("jeobts-runtime-stack"), None, 10)
            .unwrap()
            .is_empty());
        assert!(kg
            .query_central_ontology(
                Some("jeobts-runtime-stack"),
                Some("2026-04-01T00:00:00Z"),
                10
            )
            .unwrap()
            .is_empty());
    }

    #[test]
    fn central_promotion_alias_merge_cycle_guard_and_drift_rollback() {
        let kg = KgDb::open_in_memory().unwrap();

        // Promote with schema type hierarchy Service -> Component.
        let p1 = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "jeobts-gateway".into(),
                summary: "Handles HTTP and SSE routing.".into(),
                aliases: vec!["main-gateway".into()],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 2,
                confidence_bps: 9000,
                effective_at: Some("2026-03-01T00:00:00Z".into()),
                schema_type_name: Some("Service".into()),
                parent_type_name: Some("Component".into()),
            })
            .unwrap();
        assert!(p1.approved);

        // Promote under alias "main-gateway" -> merges & supersedes instead of duplicating.
        let p2 = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "main-gateway".into(),
                summary: "Handles HTTP, SSE, and capability routing.".into(),
                aliases: vec![],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::UserDirect,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 3,
                confidence_bps: 9500,
                effective_at: Some("2026-04-01T00:00:00Z".into()),
                schema_type_name: None,
                parent_type_name: None,
            })
            .unwrap();
        assert!(p2.approved);
        assert_eq!(p2.superseded_entity_id, p1.central_entity_id);
        let active = kg.query_central_ontology(None, None, 20).unwrap();
        assert_eq!(active.len(), 1);
        assert!(active[0].summary.contains("capability routing"));

        // Reverse edge Component -> Service creates a cycle/non-conservative extension -> rejected_cycle.
        let cyc = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "cycle-fact".into(),
                summary: "Attempts reverse subclass cycle.".into(),
                aliases: vec![],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 2,
                confidence_bps: 9000,
                effective_at: None,
                schema_type_name: Some("Component".into()),
                parent_type_name: Some("Service".into()),
            })
            .unwrap();
        assert!(!cyc.approved);
        assert_eq!(cyc.verdict, "rejected_cycle");

        // Drift halt triggers rollback to latest verified Ring-16 snapshot and returns rejected_drift.
        let _base_snap = kg
            .record_ontology_snapshot(RESERVED_CENTRAL_BOT_SLUG, "post-p1", None, "owner")
            .unwrap();
        kg.add_ontology_type(RESERVED_CENTRAL_BOT_SLUG, "DriftedA", None, &[])
            .unwrap();
        kg.add_ontology_type(RESERVED_CENTRAL_BOT_SLUG, "DriftedB", None, &[])
            .unwrap();
        let drift_res = kg
            .promote_to_central(&CentralPromotionRequest {
                canonical_name: "drift-fact".into(),
                summary: "Should be halted by drift.".into(),
                aliases: vec![],
                sensitivity: MemorySensitivity::ShareableDomain,
                provenance_tier: ProvenanceTier::LocalWorkspace,
                source_bot_slugs: vec!["alpha".into(), "beta".into()],
                source_session_count: 2,
                confidence_bps: 9000,
                effective_at: None,
                schema_type_name: None,
                parent_type_name: None,
            })
            .unwrap();
        assert!(!drift_res.approved);
        assert_eq!(drift_res.verdict, "rejected_drift");
        let after_ov = kg
            .ontology_drift_overview(RESERVED_CENTRAL_BOT_SLUG)
            .unwrap();
        assert_eq!(
            after_ov.snapshots.first().map(|s| s.created_by.as_str()),
            Some("rollback")
        );
    }
}
