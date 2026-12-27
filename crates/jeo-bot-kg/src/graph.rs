//! Episode ingestion, entity/relation CRUD with provenance & policy guards, alias merging,
//! bounded turn fact induction, and cross-tier `forget_by_normalized_key` cascade.

use crate::{tombstone_key_hash, KgDb, KgError, TOMBSTONE_TTL_MS};
use jeo_bot_policy::{
    can_write_policy_predicate, cap_confidence_bps, redact_secrets_and_pii, sha256_hex,
    ProvenanceTier, MAX_INDUCTION_PER_TURN, MAX_KG_EDGES_PER_BOT, MAX_KG_NODES_PER_BOT,
};
use jeo_bot_store::{normalize_memory_fact, now_iso, now_ms, random_hex};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const ALIAS_MERGE_COSINE_THRESHOLD: f32 = 0.93;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KgEpisode {
    pub id: String,
    pub bot_slug: String,
    pub source_kind: String,
    pub provenance_tier: String,
    pub source_ref: String,
    pub content_hash: String,
    pub normalized_key: String,
    pub excerpt: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KgEntity {
    pub id: String,
    pub bot_slug: String,
    pub canonical_name: String,
    pub normalized_name: String,
    pub entity_type_id: String,
    pub aliases: Vec<String>,
    pub summary: String,
    pub confidence: f64,
    pub salience: f64,
    pub provenance_id: Option<String>,
    pub canonical_redirect_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KgRelation {
    pub id: String,
    pub bot_slug: String,
    pub src_entity_id: String,
    pub predicate_id: String,
    pub dst_entity_id: String,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub recorded_at: String,
    pub confidence: f64,
    pub weight: f64,
    pub contradiction_group: Option<String>,
    pub evidence_snippet: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetKgReport {
    pub episodes_deleted: usize,
    pub entities_deleted: usize,
    pub relations_deleted: usize,
    pub vectors_deleted: usize,
    pub episodic_turns_deleted: usize,
    pub tool_recalls_deleted: usize,
    pub cache_entries_deleted: usize,
    pub tombstone_key_hash: String,
    pub wal_checkpoint_clean: bool,
}

#[derive(Debug, Clone)]
pub struct TurnFactCandidate {
    pub canonical_name: String,
    pub entity_type_id: String,
    pub summary: String,
    pub aliases: Vec<String>,
    pub confidence_bps: u32,
}

pub(crate) fn windows_overlap(
    a_from: Option<&str>,
    a_to: Option<&str>,
    b_from: Option<&str>,
    b_to: Option<&str>,
) -> bool {
    let a_starts_before_b_ends = match (a_from, b_to) {
        (Some(af), Some(bt)) => af < bt,
        _ => true,
    };
    let b_starts_before_a_ends = match (b_from, a_to) {
        (Some(bf), Some(at)) => bf < at,
        _ => true,
    };
    a_starts_before_b_ends && b_starts_before_a_ends
}

impl KgDb {
    pub fn record_tombstone(&self, bot_slug: &str, norm_key: &str) -> Result<String, KgError> {
        let key_hash = tombstone_key_hash(norm_key);
        let ts = now_iso();
        let expires_at_ms = now_ms().saturating_add(TOMBSTONE_TTL_MS);
        self.conn.execute(
            "INSERT INTO kg_tombstones(bot_slug, key_hash, expires_at_ms, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(bot_slug, key_hash) DO UPDATE SET expires_at_ms = excluded.expires_at_ms",
            params![bot_slug, key_hash, expires_at_ms, ts],
        )?;
        Ok(key_hash)
    }

    pub fn is_tombstoned(&self, bot_slug: &str, norm_key: &str) -> Result<bool, KgError> {
        if norm_key.trim().is_empty() {
            return Ok(false);
        }
        let key_hash = tombstone_key_hash(norm_key);
        let now = now_ms();
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT expires_at_ms FROM kg_tombstones WHERE bot_slug = ?1 AND key_hash = ?2 AND expires_at_ms > ?3",
                params![bot_slug, key_hash, now],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn ingest_episode(
        &self,
        bot_slug: &str,
        source_kind: &str,
        tier: ProvenanceTier,
        source_ref: &str,
        normalized_key: &str,
        raw_excerpt: &str,
    ) -> Result<KgEpisode, KgError> {
        let red_report = redact_secrets_and_pii(raw_excerpt);
        let excerpt: String = red_report.text.chars().take(2048).collect();
        let norm = if normalized_key.trim().is_empty() {
            normalize_memory_fact(&excerpt)
        } else {
            normalize_memory_fact(normalized_key)
        };
        if self.is_tombstoned(bot_slug, &norm)? {
            return Err(KgError::Tombstoned(norm));
        }
        let content_hash = format!("sha256:{}", sha256_hex(excerpt.as_bytes()));
        let redaction_counts = json!({
            "redacted_lines": red_report.redacted_lines,
            "dropped_key_blocks": red_report.dropped_key_blocks,
            "scrubbed_urls": red_report.scrubbed_urls,
            "redacted_pii": red_report.redacted_pii,
        })
        .to_string();
        let clean_ref: String = redact_secrets_and_pii(source_ref)
            .text
            .chars()
            .take(256)
            .collect();
        let tok_est = excerpt.len().div_ceil(4) as i64;
        let ts = now_iso();
        let new_id = format!("ep-{}", random_hex(6)?);

        self.with_immediate("sp_kg_episode", |conn| {
            let existing: Option<KgEpisode> = conn
                .query_row(
                    "SELECT id, bot_slug, source_kind, provenance_tier, source_ref, content_hash, normalized_key, excerpt, created_at
                     FROM kg_episodes WHERE bot_slug = ?1 AND content_hash = ?2 AND tombstoned_at IS NULL",
                    params![bot_slug, content_hash],
                    |r| {
                        Ok(KgEpisode {
                            id: r.get(0)?,
                            bot_slug: r.get(1)?,
                            source_kind: r.get(2)?,
                            provenance_tier: r.get(3)?,
                            source_ref: r.get(4)?,
                            content_hash: r.get(5)?,
                            normalized_key: r.get(6)?,
                            excerpt: r.get(7)?,
                            created_at: r.get(8)?,
                        })
                    },
                )
                .optional()?;
            if let Some(ep) = existing {
                return Ok(ep);
            }
            conn.execute(
                "INSERT INTO kg_episodes(
                    id, bot_slug, source_kind, provenance_tier, source_ref, content_hash,
                    normalized_key, excerpt, redaction_version, redaction_counts_json, token_estimate, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 2, ?9, ?10, ?11)",
                params![
                    new_id,
                    bot_slug,
                    source_kind,
                    tier.as_str(),
                    clean_ref,
                    content_hash,
                    norm,
                    excerpt,
                    redaction_counts,
                    tok_est,
                    ts
                ],
            )?;
            Ok(KgEpisode {
                id: new_id,
                bot_slug: bot_slug.to_string(),
                source_kind: source_kind.to_string(),
                provenance_tier: tier.as_str().to_string(),
                source_ref: clean_ref,
                content_hash,
                normalized_key: norm,
                excerpt,
                created_at: ts,
            })
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_entity(
        &self,
        bot_slug: &str,
        canonical_name: &str,
        entity_type_id: &str,
        raw_summary: &str,
        aliases: &[String],
        raw_confidence_bps: u32,
        tier: ProvenanceTier,
        provenance_id: Option<&str>,
    ) -> Result<KgEntity, KgError> {
        let _ = self.ensure_quota_headroom()?;
        let clean_name: String = redact_secrets_and_pii(canonical_name)
            .text
            .trim()
            .chars()
            .take(160)
            .collect();
        let norm_name = normalize_memory_fact(&clean_name);
        if norm_name.is_empty() {
            return Err(KgError::InvalidArg("entity name cannot be empty".into()));
        }
        let clean_summary: String = redact_secrets_and_pii(raw_summary)
            .text
            .chars()
            .take(1024)
            .collect();
        if self.is_tombstoned(bot_slug, &norm_name)?
            || self.is_tombstoned(bot_slug, &normalize_memory_fact(&clean_summary))?
        {
            return Err(KgError::Tombstoned(norm_name));
        }
        let clean_aliases: Vec<String> = aliases
            .iter()
            .map(|a| redact_secrets_and_pii(a).text.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        let aliases_json = serde_json::to_string(&clean_aliases)?;
        let aliases_text = clean_aliases.join(" ");
        let conf_bps = cap_confidence_bps(tier, raw_confidence_bps);
        let confidence = f64::from(conf_bps) / 10_000.0;
        let ts = now_iso();
        let new_id = format!("ent-{}", random_hex(6)?);

        self.with_immediate("sp_kg_entity", |conn| {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT id FROM kg_entities WHERE bot_slug = ?1 AND normalized_name = ?2 AND tombstoned_at IS NULL AND canonical_redirect_id IS NULL",
                    params![bot_slug, norm_name],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(eid) = existing {
                conn.execute(
                    "UPDATE kg_entities
                     SET summary = ?1, aliases_json = ?2, aliases_text = ?3,
                         confidence = ?4, access_count = access_count + 1,
                         updated_at = ?5, last_accessed_at = ?5
                     WHERE id = ?6",
                    params![clean_summary, aliases_json, aliases_text, confidence, ts, eid],
                )?;
                return Ok(KgEntity {
                    id: eid,
                    bot_slug: bot_slug.to_string(),
                    canonical_name: clean_name,
                    normalized_name: norm_name,
                    entity_type_id: entity_type_id.to_string(),
                    aliases: clean_aliases,
                    summary: clean_summary,
                    confidence,
                    salience: 1.0,
                    provenance_id: provenance_id.map(str::to_string),
                    canonical_redirect_id: None,
                });
            }

            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM kg_entities WHERE bot_slug = ?1 AND tombstoned_at IS NULL",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize >= MAX_KG_NODES_PER_BOT {
                return Err(KgError::SchemaCapExceeded(format!(
                    "bot '{bot_slug}' reached MAX_KG_NODES_PER_BOT ({MAX_KG_NODES_PER_BOT})"
                )));
            }
            conn.execute(
                "INSERT INTO kg_entities(
                    id, bot_slug, canonical_name, normalized_name, entity_type_id,
                    aliases_json, aliases_text, summary, attributes_json, confidence,
                    salience, access_count, provenance_id, created_at, updated_at, last_accessed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}', ?9, 1.0, 1, ?10, ?11, ?11, ?11)",
                params![
                    new_id,
                    bot_slug,
                    clean_name,
                    norm_name,
                    entity_type_id,
                    aliases_json,
                    aliases_text,
                    clean_summary,
                    confidence,
                    provenance_id,
                    ts
                ],
            )?;
            Ok(KgEntity {
                id: new_id,
                bot_slug: bot_slug.to_string(),
                canonical_name: clean_name,
                normalized_name: norm_name,
                entity_type_id: entity_type_id.to_string(),
                aliases: clean_aliases,
                summary: clean_summary,
                confidence,
                salience: 1.0,
                provenance_id: provenance_id.map(str::to_string),
                canonical_redirect_id: None,
            })
        })
    }

    pub fn merge_entity_alias(
        &self,
        bot_slug: &str,
        alias_entity_id: &str,
        canonical_entity_id: &str,
        cosine_similarity: f32,
    ) -> Result<bool, KgError> {
        if alias_entity_id == canonical_entity_id
            || cosine_similarity < ALIAS_MERGE_COSINE_THRESHOLD
        {
            return Ok(false);
        }
        let ts = now_iso();
        self.with_immediate("sp_kg_merge_alias", |conn| {
            let alias_name: Option<String> = conn
                .query_row(
                    "SELECT canonical_name FROM kg_entities WHERE id = ?1 AND bot_slug = ?2 AND tombstoned_at IS NULL",
                    params![alias_entity_id, bot_slug],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(alias_name) = alias_name else {
                return Ok(false);
            };
            let target_aliases_raw: Option<String> = conn
                .query_row(
                    "SELECT aliases_json FROM kg_entities WHERE id = ?1 AND bot_slug = ?2 AND tombstoned_at IS NULL",
                    params![canonical_entity_id, bot_slug],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(target_aliases_raw) = target_aliases_raw else {
                return Ok(false);
            };
            let mut aliases: Vec<String> =
                serde_json::from_str(&target_aliases_raw).unwrap_or_default();
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(&alias_name)) {
                aliases.push(alias_name);
            }
            let aliases_json = serde_json::to_string(&aliases)?;
            let aliases_text = aliases.join(" ");
            conn.execute(
                "UPDATE kg_entities SET aliases_json = ?1, aliases_text = ?2, updated_at = ?3 WHERE id = ?4",
                params![aliases_json, aliases_text, ts, canonical_entity_id],
            )?;
            conn.execute(
                "UPDATE kg_entities SET canonical_redirect_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![canonical_entity_id, ts, alias_entity_id],
            )?;
            Ok(true)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_relation(
        &self,
        bot_slug: &str,
        src_entity_id: &str,
        predicate_id: &str,
        dst_entity_id: &str,
        valid_from: Option<&str>,
        valid_to: Option<&str>,
        raw_confidence_bps: u32,
        tier: ProvenanceTier,
        provenance_id: Option<&str>,
        evidence: &str,
    ) -> Result<KgRelation, KgError> {
        let _ = self.ensure_quota_headroom()?;
        let (pred_name, is_functional): (String, i64) = self
            .conn
            .query_row(
                "SELECT name, is_functional FROM ontology_predicates WHERE id = ?1 AND bot_slug = ?2",
                params![predicate_id, bot_slug],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| KgError::NotFound(format!("predicate '{predicate_id}'")))?;
        if !can_write_policy_predicate(tier, &pred_name) {
            return Err(KgError::PolicyRejected(format!(
                "provenance tier '{}' cannot write policy/permission predicate '{pred_name}'",
                tier.as_str()
            )));
        }
        let clean_evidence: String = redact_secrets_and_pii(evidence)
            .text
            .chars()
            .take(512)
            .collect();
        let conf_bps = cap_confidence_bps(tier, raw_confidence_bps);
        let confidence = f64::from(conf_bps) / 10_000.0;
        let ts = now_iso();
        let rel_id = format!("rel-{}", random_hex(6)?);

        self.with_immediate("sp_kg_relation", |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM kg_relations WHERE bot_slug = ?1 AND tombstoned_at IS NULL",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize >= MAX_KG_EDGES_PER_BOT {
                return Err(KgError::SchemaCapExceeded(format!(
                    "bot '{bot_slug}' reached MAX_KG_EDGES_PER_BOT ({MAX_KG_EDGES_PER_BOT})"
                )));
            }

            let mut contradiction_group: Option<String> = None;
            let mut supersedes_rel_id: Option<String> = None;
            if is_functional != 0 {
                let mut stmt = conn.prepare(
                    "SELECT id, dst_entity_id, valid_from, valid_to, contradiction_group
                     FROM kg_relations
                     WHERE bot_slug = ?1 AND src_entity_id = ?2 AND predicate_id = ?3
                       AND tombstoned_at IS NULL AND retracted_at IS NULL",
                )?;
                let existing =
                    stmt.query_map(params![bot_slug, src_entity_id, predicate_id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                        ))
                    })?;
                for item in existing {
                    let (eid, edst, evf, evt, ecg) = item?;
                    if edst == dst_entity_id {
                        continue;
                    }
                    if windows_overlap(valid_from, valid_to, evf.as_deref(), evt.as_deref()) {
                        let grp =
                            ecg.unwrap_or_else(|| format!("cg-{src_entity_id}-{predicate_id}"));
                        conn.execute(
                            "UPDATE kg_relations SET contradiction_group = ?1 WHERE id = ?2",
                            params![grp, eid],
                        )?;
                        contradiction_group = Some(grp);
                    } else {
                        supersedes_rel_id = Some(eid);
                    }
                }
            }

            conn.execute(
                "INSERT INTO kg_relations(
                    id, bot_slug, src_entity_id, predicate_id, dst_entity_id,
                    valid_from, valid_to, recorded_at, supersedes_rel_id, provenance_id,
                    confidence, weight, contradiction_group, evidence_snippet
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12, ?13)",
                params![
                    rel_id,
                    bot_slug,
                    src_entity_id,
                    predicate_id,
                    dst_entity_id,
                    valid_from,
                    valid_to,
                    ts,
                    supersedes_rel_id,
                    provenance_id,
                    confidence,
                    contradiction_group,
                    clean_evidence
                ],
            )?;

            Ok(KgRelation {
                id: rel_id,
                bot_slug: bot_slug.to_string(),
                src_entity_id: src_entity_id.to_string(),
                predicate_id: predicate_id.to_string(),
                dst_entity_id: dst_entity_id.to_string(),
                valid_from: valid_from.map(str::to_string),
                valid_to: valid_to.map(str::to_string),
                recorded_at: ts,
                confidence,
                weight: confidence,
                contradiction_group,
                evidence_snippet: clean_evidence,
            })
        })
    }

    pub fn induce_turn_facts(
        &self,
        bot_slug: &str,
        candidates: &[TurnFactCandidate],
        tier: ProvenanceTier,
        provenance_id: Option<&str>,
    ) -> Result<Vec<KgEntity>, KgError> {
        let mut out = Vec::new();
        for cand in candidates.iter().take(MAX_INDUCTION_PER_TURN) {
            let ent = self.upsert_entity(
                bot_slug,
                &cand.canonical_name,
                &cand.entity_type_id,
                &cand.summary,
                &cand.aliases,
                cand.confidence_bps,
                tier,
                provenance_id,
            )?;
            out.push(ent);
        }
        Ok(out)
    }

    /// Cross-tier cascade forget inside `kg.db`: records 14-day hashed tombstone, deletes
    /// matching episodes/relations/entities (trigger syncs `kg_fts`), vectors, episodic turns
    /// (trigger syncs `episodic_fts`), tool recall rows, and L2 cache; runs FTS5 `'optimize'`;
    /// checks `PRAGMA wal_checkpoint(TRUNCATE)` `(busy, log, checkpointed)`.
    pub fn forget_by_normalized_key(
        &self,
        bot_slug: &str,
        norm_key: &str,
    ) -> Result<ForgetKgReport, KgError> {
        let norm = normalize_memory_fact(norm_key);
        if norm.is_empty() {
            return Err(KgError::InvalidArg("normalized key cannot be empty".into()));
        }
        let pattern = format!("%{norm}%");
        let mut report = ForgetKgReport::default();

        self.with_immediate("sp_kg_forget_cascade", |conn| {
            let key_hash = tombstone_key_hash(&norm);
            let ts = now_iso();
            let expires_at_ms = now_ms().saturating_add(TOMBSTONE_TTL_MS);
            conn.execute(
                "INSERT INTO kg_tombstones(bot_slug, key_hash, expires_at_ms, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(bot_slug, key_hash) DO UPDATE SET expires_at_ms = excluded.expires_at_ms",
                params![bot_slug, key_hash, expires_at_ms, ts],
            )?;
            report.tombstone_key_hash = key_hash;

            let ep_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM kg_episodes
                     WHERE bot_slug = ?1 AND (normalized_key = ?2 OR lower(excerpt) LIKE ?3)",
                )?;
                let rows = stmt.query_map(params![bot_slug, norm, pattern], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            let ent_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM kg_entities
                     WHERE bot_slug = ?1 AND (
                         normalized_name = ?2 OR lower(summary) LIKE ?3 OR lower(aliases_text) LIKE ?3
                     )",
                )?;
                let rows = stmt.query_map(params![bot_slug, norm, pattern], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };

            let mut all_ent_ids = ent_ids;
            for eid in &ep_ids {
                let mut stmt = conn.prepare(
                    "SELECT id FROM kg_entities WHERE bot_slug = ?1 AND provenance_id = ?2",
                )?;
                let rows = stmt.query_map(params![bot_slug, eid], |r| r.get::<_, String>(0))?;
                for row in rows {
                    let id = row?;
                    if !all_ent_ids.contains(&id) {
                        all_ent_ids.push(id);
                    }
                }
            }

            // Delete relations referencing episodes, entities, or matching evidence text.
            for eid in &ep_ids {
                report.relations_deleted += conn.execute(
                    "DELETE FROM kg_relations WHERE bot_slug = ?1 AND provenance_id = ?2",
                    params![bot_slug, eid],
                )?;
            }
            for ent_id in &all_ent_ids {
                report.relations_deleted += conn.execute(
                    "DELETE FROM kg_relations WHERE bot_slug = ?1 AND (src_entity_id = ?2 OR dst_entity_id = ?2)",
                    params![bot_slug, ent_id],
                )?;
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE target_kind = 'entity' AND target_id = ?1",
                    params![ent_id],
                )?;
                // Trigger `trg_kg_entities_ad` removes row from `kg_fts` — ZERO direct DELETE FROM kg_fts!
                report.entities_deleted += conn.execute(
                    "DELETE FROM kg_entities WHERE id = ?1",
                    params![ent_id],
                )?;
            }
            report.relations_deleted += conn.execute(
                "DELETE FROM kg_relations WHERE bot_slug = ?1 AND lower(evidence_snippet) LIKE ?2",
                params![bot_slug, pattern],
            )?;
            for eid in &ep_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE target_kind = 'episode' AND target_id = ?1",
                    params![eid],
                )?;
                report.episodes_deleted += conn.execute(
                    "DELETE FROM kg_episodes WHERE id = ?1",
                    params![eid],
                )?;
            }

            // Trigger `trg_episodic_turns_ad` removes rows from `episodic_fts`.
            report.episodic_turns_deleted += conn.execute(
                "DELETE FROM episodic_turns WHERE bot_slug = ?1 AND lower(content_redacted) LIKE ?2",
                params![bot_slug, pattern],
            )?;

            report.tool_recalls_deleted += conn.execute(
                "DELETE FROM tool_output_recall WHERE lower(CAST(raw_blob AS TEXT)) LIKE ?1",
                params![pattern],
            )?;
            report.cache_entries_deleted += conn.execute(
                "DELETE FROM jev_cache WHERE lower(response_json) LIKE ?1",
                params![pattern],
            )?;
            conn.execute(
                "DELETE FROM jev_shadow_log WHERE lower(baseline_choice) LIKE ?1 OR lower(jev_choice) LIKE ?1",
                params![pattern],
            )?;
            // Trigger `trg_skill_registry_au` scrubs `skill_catalog_fts` — ZERO direct DELETE on FTS5!
            conn.execute(
                "UPDATE skill_registry SET description = '[forgotten]'
                 WHERE bot_slug = ?1 AND (derived_from_key_hash = ?2 OR lower(description) LIKE ?3)",
                params![bot_slug, report.tombstone_key_hash, pattern],
            )?;
            // Trigger `trg_code_chunks_ad` scrubs `code_chunks_fts` — ZERO direct DELETE on FTS5!
            let chunk_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM code_chunks WHERE lower(content_redacted) LIKE ?1",
                )?;
                let rows = stmt.query_map(params![pattern], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for cid in chunk_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE target_kind = 'code_chunk' AND target_id = ?1",
                    params![cid],
                )?;
                conn.execute("DELETE FROM code_chunks WHERE id = ?1", params![cid])?;
            }

            conn.execute_batch(
                "INSERT INTO kg_fts(kg_fts) VALUES('optimize');
                 INSERT INTO episodic_fts(episodic_fts) VALUES('optimize');
                 INSERT INTO skill_catalog_fts(skill_catalog_fts) VALUES('optimize');
                 INSERT INTO code_chunks_fts(code_chunks_fts) VALUES('optimize');",
            )?;
            Ok(())
        })?;

        report.wal_checkpoint_clean = self.try_checkpoint_truncate_or_mark_pending()?;
        Ok(report)
    }
}
