//! Episode ingestion, entity/relation CRUD with provenance & policy guards, alias merging,
//! bounded turn fact induction, and cross-tier `forget_by_normalized_key` cascade.

use crate::ontology::{is_subtype_of, load_type_parents};
use crate::{tombstone_key_hash, KgDb, KgError, TOMBSTONE_TTL_MS};
use jeo_bot_policy::{
    can_write_policy_predicate, cap_confidence_bps, redact_and_collapse_single_line,
    redact_secrets_and_pii, sha256_hex, ProvenanceTier, MAX_INDUCTION_PER_TURN,
    MAX_KG_EDGES_PER_BOT, MAX_KG_NODES_PER_BOT,
};
use jeo_bot_store::{normalize_memory_fact, now_iso, now_ms, random_hex};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const ALIAS_MERGE_COSINE_THRESHOLD: f32 = 0.93;

pub fn parse_provenance_tier(raw: &str) -> ProvenanceTier {
    match raw {
        "user_direct" => ProvenanceTier::UserDirect,
        "local_workspace" => ProvenanceTier::LocalWorkspace,
        "channel_verified" => ProvenanceTier::ChannelVerified,
        "external_tool" => ProvenanceTier::ExternalTool,
        "model_inferred" => ProvenanceTier::ModelInferred,
        _ => ProvenanceTier::Untrusted,
    }
}

pub(crate) fn text_matches_forgotten_key(raw: &str, norm_key: &str) -> bool {
    jeo_bot_store::contains_normalized_key_on_token_boundary(raw, norm_key)
}

fn tombstone_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let push_piece = |piece: &str, kind: u8, out: &mut Vec<String>| {
        if piece.is_empty() || out.len() >= 4096 {
            return;
        }
        if kind == 2 {
            if jeo_bot_store::KO_PARTICLES_AND_COPULAS.contains(&piece) {
                return;
            }
            let s = jeo_bot_store::strip_ko_particle(piece);
            if !s.is_empty() {
                out.push(s.to_string());
            }
        } else {
            out.push(piece.to_string());
        }
    };
    for raw in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let lower = raw.to_lowercase();
        let trimmed = lower.trim_matches(|c| c == '_' || c == '-');
        if trimmed.is_empty() {
            continue;
        }
        let stem = jeo_bot_store::strip_ko_particle(trimmed);
        if stem.is_empty() {
            continue;
        }
        // R3-M1: Split ASCII alphanumeric <-> Hangul transitions (e.g. "giraffe77인가요").
        let mut cur = String::new();
        let mut prev_kind: Option<u8> = None;
        for ch in stem.chars() {
            let kind = if jeo_bot_store::is_hangul_char(ch) {
                2
            } else if ch.is_ascii_alphanumeric() {
                1
            } else {
                0
            };
            if let Some(pk) = prev_kind {
                if (pk == 1 && kind == 2) || (pk == 2 && kind == 1) {
                    push_piece(&cur, pk, &mut out);
                    cur.clear();
                }
            }
            cur.push(ch);
            prev_kind = Some(kind);
        }
        if let Some(pk) = prev_kind {
            push_piece(&cur, pk, &mut out);
        }
        if out.len() >= 4096 {
            break;
        }
    }
    out
}

fn is_specific_single_token(tok: &str) -> bool {
    tok.chars().any(|c| c.is_ascii_digit())
        || tok.contains('_')
        || tok.contains('-')
        || tok.chars().count() >= 16
}

fn tombstone_descriptor(norm_key: &str) -> (String, String, i64, i64) {
    let norm = normalize_memory_fact(norm_key);
    let key_hash = tombstone_key_hash(&norm);
    let toks = tombstone_tokens(&norm);
    let token_count = toks.len() as i64;
    let token_hash = if toks.is_empty() {
        String::new()
    } else {
        tombstone_key_hash(&toks.join(" "))
    };
    let allow_subspan =
        if token_count >= 2 || (token_count == 1 && is_specific_single_token(&toks[0])) {
            1
        } else {
            0
        };
    (key_hash, token_hash, token_count, allow_subspan)
}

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
    #[serde(default)]
    pub memory_blocks_scrubbed: usize,
    #[serde(default)]
    pub central_entities_deleted: usize,
    #[serde(default)]
    pub promotion_logs_deleted: usize,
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
        let (key_hash, token_hash, token_count, allow_subspan) = tombstone_descriptor(norm_key);
        let ts = now_iso();
        let expires_at_ms = now_ms().saturating_add(TOMBSTONE_TTL_MS);
        self.conn.execute(
            "INSERT INTO kg_tombstones(bot_slug, key_hash, token_hash, token_count, allow_subspan_match, expires_at_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(bot_slug, key_hash) DO UPDATE SET
               token_hash = excluded.token_hash,
               token_count = excluded.token_count,
               allow_subspan_match = excluded.allow_subspan_match,
               expires_at_ms = excluded.expires_at_ms",
            params![
                bot_slug,
                key_hash,
                token_hash,
                token_count,
                allow_subspan,
                expires_at_ms,
                ts
            ],
        )?;
        Ok(key_hash)
    }

    pub fn is_tombstoned(&self, bot_slug: &str, norm_key: &str) -> Result<bool, KgError> {
        let norm = normalize_memory_fact(norm_key);
        if norm.is_empty() {
            return Ok(false);
        }
        let key_hash = tombstone_key_hash(&norm);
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

    pub fn contains_active_tombstone(&self, bot_slug: &str, text: &str) -> Result<bool, KgError> {
        if text.trim().is_empty() {
            return Ok(false);
        }
        let now = now_ms();
        let active: Vec<(String, String, i64, i64)> = {
            let mut stmt = self.conn.prepare(
                "SELECT key_hash, token_hash, token_count, allow_subspan_match
                 FROM kg_tombstones WHERE bot_slug = ?1 AND expires_at_ms > ?2",
            )?;
            let rows = stmt.query_map(params![bot_slug, now], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        if active.is_empty() {
            return Ok(false);
        }
        let mut exact_key_hashes: BTreeSet<String> = BTreeSet::new();
        let mut whole_token_hashes: BTreeSet<String> = BTreeSet::new();
        let mut subspan_by_len: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        let mut legacy_key_hashes: BTreeSet<String> = BTreeSet::new();
        for (key_hash, token_hash, token_count, allow_subspan) in active {
            exact_key_hashes.insert(key_hash.clone());
            if token_hash.is_empty() {
                whole_token_hashes.insert(key_hash.clone());
                if token_count == 0 && allow_subspan != 0 {
                    legacy_key_hashes.insert(key_hash);
                }
            } else {
                whole_token_hashes.insert(token_hash.clone());
                if allow_subspan != 0 && token_count > 0 {
                    subspan_by_len
                        .entry(token_count as usize)
                        .or_default()
                        .insert(token_hash);
                }
            }
        }

        let full_norm = normalize_memory_fact(text);
        if !full_norm.is_empty() && exact_key_hashes.contains(&tombstone_key_hash(&full_norm)) {
            return Ok(true);
        }
        let all_tokens = tombstone_tokens(text);
        if !all_tokens.is_empty()
            && whole_token_hashes.contains(&tombstone_key_hash(&all_tokens.join(" ")))
        {
            return Ok(true);
        }

        for line in text.lines() {
            let ln = normalize_memory_fact(line);
            if !ln.is_empty() && exact_key_hashes.contains(&tombstone_key_hash(&ln)) {
                return Ok(true);
            }
            let ltoks = tombstone_tokens(line);
            if !ltoks.is_empty()
                && whole_token_hashes.contains(&tombstone_key_hash(&ltoks.join(" ")))
            {
                return Ok(true);
            }
        }

        // Exact-length canonical token subspan checks (no 8-word / 128-word blind spots,
        // and common single-word keys stay whole-input/whole-line only).
        for (len, hashes) in &subspan_by_len {
            if all_tokens.len() >= *len {
                for start in 0..=all_tokens.len() - *len {
                    let window = all_tokens[start..start + *len].join(" ");
                    if hashes.contains(&tombstone_key_hash(&window)) {
                        return Ok(true);
                    }
                }
            }
            if *len == 1 {
                for tok in &all_tokens {
                    if tok.contains('_') || tok.contains('-') {
                        for sub in tok.split(['_', '-']) {
                            let stemmed = jeo_bot_store::strip_ko_particle(sub);
                            if !stemmed.is_empty() && hashes.contains(&tombstone_key_hash(stemmed))
                            {
                                return Ok(true);
                            }
                        }
                    }
                }
            }
        }

        if !legacy_key_hashes.is_empty() {
            let words: Vec<&str> = full_norm.split_whitespace().take(128).collect();
            for start in 0..words.len() {
                let max_len = 8usize.min(words.len() - start);
                for len in 1..=max_len {
                    let window = words[start..start + len].join(" ");
                    if legacy_key_hashes.contains(&tombstone_key_hash(&window)) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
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
        let _ = self.ensure_quota_headroom()?;
        let red_report = redact_secrets_and_pii(raw_excerpt);
        let excerpt: String = red_report.text.chars().take(2048).collect();
        let norm = if normalized_key.trim().is_empty() {
            normalize_memory_fact(&excerpt)
        } else {
            // L3: Always redact caller-supplied normalized_key before normalizing/storing.
            normalize_memory_fact(&redact_and_collapse_single_line(normalized_key))
        };
        if self.contains_active_tombstone(bot_slug, &norm)?
            || self.contains_active_tombstone(bot_slug, &excerpt)?
        {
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
        let clean_ref: String = redact_and_collapse_single_line(source_ref)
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
        let clean_name: String = redact_and_collapse_single_line(canonical_name)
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
        if self.contains_active_tombstone(bot_slug, &clean_name)?
            || self.contains_active_tombstone(bot_slug, &clean_summary)?
        {
            return Err(KgError::Tombstoned(norm_name));
        }
        let clean_aliases: Vec<String> = aliases
            .iter()
            .map(|a| redact_and_collapse_single_line(a))
            .filter(|a| !a.is_empty())
            .collect();
        let aliases_json = serde_json::to_string(&clean_aliases)?;
        let aliases_text = clean_aliases.join(" ");
        let conf_bps = cap_confidence_bps(tier, raw_confidence_bps);
        let confidence = f64::from(conf_bps) / 10_000.0;
        let ts = now_iso();
        let new_id = format!("ent-{}", random_hex(6)?);

        self.with_immediate("sp_kg_entity", |conn| {
            let valid_type: Option<String> = conn
                .query_row(
                    "SELECT id FROM ontology_types WHERE id = ?1 AND bot_slug = ?2 AND status != 'deprecated'",
                    params![entity_type_id, bot_slug],
                    |r| r.get(0),
                )
                .optional()?;
            if valid_type.is_none() {
                return Err(KgError::PolicyRejected(format!(
                    "entity type '{entity_type_id}' does not exist for bot '{bot_slug}'"
                )));
            }
            let existing: Option<(String, String, Option<String>)> = conn
                .query_row(
                    "SELECT e.id, e.provenance_tier, ep.provenance_tier
                     FROM kg_entities e
                     LEFT JOIN kg_episodes ep ON ep.id = e.provenance_id
                     WHERE e.bot_slug = ?1 AND e.normalized_name = ?2
                       AND e.tombstoned_at IS NULL AND e.canonical_redirect_id IS NULL
                       AND e.valid_until IS NULL",
                    params![bot_slug, norm_name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((eid, stored_tier_s, ep_tier_s)) = existing {
                let stored_tier = parse_provenance_tier(&stored_tier_s);
                let ep_tier = ep_tier_s
                    .as_deref()
                    .map(parse_provenance_tier)
                    .unwrap_or(stored_tier);
                let existing_tier = stored_tier.max(ep_tier);
                // H7: Enforce provenance monotonicity — lower-trust sources cannot overwrite higher-trust entities.
                if tier < existing_tier {
                    return Err(KgError::PolicyRejected(format!(
                        "provenance tier '{}' cannot overwrite existing '{}' entity '{clean_name}'",
                        tier.as_str(),
                        existing_tier.as_str()
                    )));
                }
                conn.execute(
                    "UPDATE kg_entities
                     SET summary = ?1, aliases_json = ?2, aliases_text = ?3,
                         confidence = ?4, provenance_id = COALESCE(?5, provenance_id),
                         provenance_tier = ?6, access_count = access_count + 1,
                         updated_at = ?7, last_accessed_at = ?7
                     WHERE id = ?8",
                    params![
                        clean_summary,
                        aliases_json,
                        aliases_text,
                        confidence,
                        provenance_id,
                        tier.as_str(),
                        ts,
                        eid
                    ],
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
                    salience, access_count, provenance_id, provenance_tier, created_at, updated_at, last_accessed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}', ?9, 1.0, 1, ?10, ?11, ?12, ?12, ?12)",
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
                    tier.as_str(),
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
            // R3-L5: Compare each entity's OWN provenance_tier (never upgraded by a cited episode).
            let alias_row: Option<(i64, String, String, String, String)> = conn
                .query_row(
                    "SELECT rowid_id, canonical_name, aliases_text, summary, provenance_tier
                     FROM kg_entities
                     WHERE id = ?1 AND bot_slug = ?2 AND tombstoned_at IS NULL",
                    params![alias_entity_id, bot_slug],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let Some((alias_rowid_id, alias_name, alias_aliases_text, alias_summary, alias_tier_s)) =
                alias_row
            else {
                return Ok(false);
            };
            let target_row: Option<(String, String)> = conn
                .query_row(
                    "SELECT aliases_json, provenance_tier
                     FROM kg_entities
                     WHERE id = ?1 AND bot_slug = ?2 AND tombstoned_at IS NULL",
                    params![canonical_entity_id, bot_slug],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((target_aliases_raw, target_tier_s)) = target_row else {
                return Ok(false);
            };
            let alias_tier = parse_provenance_tier(&alias_tier_s);
            let canon_tier = parse_provenance_tier(&target_tier_s);
            // R2-M7: Enforce provenance monotonicity — higher-trust entity cannot redirect into lower-trust entity.
            if canon_tier < alias_tier {
                return Err(KgError::PolicyRejected(format!(
                    "cannot redirect '{}' entity '{}' into lower-trust '{}' entity '{}'",
                    alias_tier.as_str(),
                    alias_entity_id,
                    canon_tier.as_str(),
                    canonical_entity_id
                )));
            }
            let mut aliases: Vec<String> =
                serde_json::from_str(&target_aliases_raw).unwrap_or_default();
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(&alias_name)) {
                aliases.push(alias_name.clone());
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
            // 1. Delete direct edges between alias and canonical to prevent self-loops.
            conn.execute(
                "DELETE FROM kg_relations
                 WHERE bot_slug = ?1
                   AND (
                       (src_entity_id = ?2 AND dst_entity_id = ?3)
                       OR (src_entity_id = ?3 AND dst_entity_id = ?2)
                   )",
                params![bot_slug, alias_entity_id, canonical_entity_id],
            )?;
            // Track edges that are moved from alias -> canonical so tie-breaking favors canonical edges.
            let moved_edge_ids: BTreeSet<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM kg_relations
                     WHERE bot_slug = ?1
                       AND (
                           (src_entity_id = ?2 AND dst_entity_id != ?3 AND dst_entity_id != ?2)
                           OR (dst_entity_id = ?2 AND src_entity_id != ?3 AND src_entity_id != ?2)
                       )",
                )?;
                let rows = stmt.query_map(
                    params![bot_slug, alias_entity_id, canonical_entity_id],
                    |r| r.get::<_, String>(0),
                )?;
                rows.collect::<Result<BTreeSet<_>, _>>()?
            };
            conn.execute(
                "UPDATE kg_relations SET src_entity_id = ?1
                 WHERE bot_slug = ?2 AND src_entity_id = ?3
                   AND dst_entity_id != ?1 AND dst_entity_id != ?3",
                params![canonical_entity_id, bot_slug, alias_entity_id],
            )?;
            conn.execute(
                "UPDATE kg_relations SET dst_entity_id = ?1
                 WHERE bot_slug = ?2 AND dst_entity_id = ?3
                   AND src_entity_id != ?1 AND src_entity_id != ?3",
                params![canonical_entity_id, bot_slug, alias_entity_id],
            )?;
            // 2. Deduplicate colliding (src, predicate, dst) edges touching canonical,
            //    keeping non-tombstoned / non-retracted / highest-confidence edge.
            let dup_groups: Vec<(String, String, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT src_entity_id, predicate_id, dst_entity_id
                     FROM kg_relations
                     WHERE bot_slug = ?1 AND (src_entity_id = ?2 OR dst_entity_id = ?2)
                     GROUP BY src_entity_id, predicate_id, dst_entity_id
                     HAVING COUNT(*) > 1",
                )?;
                let rows = stmt.query_map(params![bot_slug, canonical_entity_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for (src_id, pred_id, dst_id) in dup_groups {
                let mut candidates: Vec<(String, bool, bool, f64, bool, String)> = {
                    let mut stmt = conn.prepare(
                        "SELECT id, tombstoned_at IS NOT NULL, retracted_at IS NOT NULL, confidence, recorded_at
                         FROM kg_relations
                         WHERE bot_slug = ?1 AND src_entity_id = ?2 AND predicate_id = ?3 AND dst_entity_id = ?4",
                    )?;
                    let rows = stmt.query_map(params![bot_slug, src_id, pred_id, dst_id], |r| {
                        let id: String = r.get(0)?;
                        let from_alias = moved_edge_ids.contains(&id);
                        Ok((id, r.get(1)?, r.get(2)?, r.get(3)?, from_alias, r.get(4)?))
                    })?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                candidates.sort_by(|a, b| {
                    a.1.cmp(&b.1)
                        .then_with(|| a.2.cmp(&b.2))
                        .then_with(|| b.3.total_cmp(&a.3))
                        .then_with(|| a.4.cmp(&b.4))
                        .then_with(|| b.5.cmp(&a.5))
                        .then_with(|| a.0.cmp(&b.0))
                });
                for dup in candidates.into_iter().skip(1) {
                    conn.execute("DELETE FROM kg_relations WHERE id = ?1", params![dup.0])?;
                }
            }
            // 3. Enforce functional predicate & max_cardinality constraints on moved outgoing edges
            //    (tombstoning lower-confidence / alias edges on conflict).
            let constrained_preds: Vec<(String, i64, Option<i64>)> = {
                let mut stmt = conn.prepare(
                    "SELECT DISTINCT p.id, p.is_functional, p.max_cardinality
                     FROM kg_relations r
                     JOIN ontology_predicates p ON p.id = r.predicate_id
                     WHERE r.bot_slug = ?1
                       AND r.src_entity_id = ?2
                       AND r.tombstoned_at IS NULL
                       AND r.retracted_at IS NULL
                       AND (p.is_functional != 0 OR p.max_cardinality IS NOT NULL)",
                )?;
                let rows = stmt.query_map(params![bot_slug, canonical_entity_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for (pred_id, is_functional, max_cardinality) in constrained_preds {
                struct EdgeCandidate {
                    id: String,
                    dst: String,
                    valid_from: Option<String>,
                    valid_to: Option<String>,
                    confidence: f64,
                    from_alias: bool,
                    recorded_at: String,
                }
                let mut edges: Vec<EdgeCandidate> = {
                    let mut stmt = conn.prepare(
                        "SELECT id, dst_entity_id, valid_from, valid_to, confidence, recorded_at
                         FROM kg_relations
                         WHERE bot_slug = ?1 AND src_entity_id = ?2 AND predicate_id = ?3
                           AND tombstoned_at IS NULL AND retracted_at IS NULL",
                    )?;
                    let rows =
                        stmt.query_map(params![bot_slug, canonical_entity_id, pred_id], |r| {
                            let id: String = r.get(0)?;
                            let from_alias = moved_edge_ids.contains(&id);
                            Ok(EdgeCandidate {
                                id,
                                dst: r.get(1)?,
                                valid_from: r.get(2)?,
                                valid_to: r.get(3)?,
                                confidence: r.get(4)?,
                                from_alias,
                                recorded_at: r.get(5)?,
                            })
                        })?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                // Prefer highest confidence, then canonical (non-alias) edge, then newest.
                edges.sort_by(|a, b| {
                    b.confidence
                        .total_cmp(&a.confidence)
                        .then_with(|| a.from_alias.cmp(&b.from_alias))
                        .then_with(|| b.recorded_at.cmp(&a.recorded_at))
                        .then_with(|| a.id.cmp(&b.id))
                });
                let mut kept: Vec<(String, Option<String>, Option<String>)> = Vec::new();
                for edge in edges {
                    let conflict = if is_functional != 0 {
                        kept.iter().any(|(kdst, kvf, kvt)| {
                            kdst != &edge.dst
                                && windows_overlap(
                                    edge.valid_from.as_deref(),
                                    edge.valid_to.as_deref(),
                                    kvf.as_deref(),
                                    kvt.as_deref(),
                                )
                        })
                    } else if let Some(raw_limit) = max_cardinality {
                        match usize::try_from(raw_limit) {
                            Ok(limit) => {
                                let mut overlapping_dsts = BTreeSet::new();
                                for (kdst, kvf, kvt) in &kept {
                                    if windows_overlap(
                                        edge.valid_from.as_deref(),
                                        edge.valid_to.as_deref(),
                                        kvf.as_deref(),
                                        kvt.as_deref(),
                                    ) {
                                        overlapping_dsts.insert(kdst.clone());
                                    }
                                }
                                overlapping_dsts.insert(edge.dst.clone());
                                overlapping_dsts.len() > limit
                            }
                            Err(_) => true,
                        }
                    } else {
                        false
                    };
                    if conflict {
                        conn.execute(
                            "UPDATE kg_relations SET tombstoned_at = ?1 WHERE id = ?2",
                            params![ts, edge.id],
                        )?;
                    } else {
                        kept.push((edge.dst, edge.valid_from, edge.valid_to));
                    }
                }
            }
            // 4. Clean up alias FTS5 entry (trg_kg_entities_au does not watch canonical_redirect_id)
            //    and stale alias vectors.
            conn.execute(
                "INSERT INTO kg_fts(kg_fts, rowid, canonical_name, aliases_text, summary, bot_slug, id)
                 VALUES ('delete', ?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    alias_rowid_id,
                    alias_name,
                    alias_aliases_text,
                    alias_summary,
                    bot_slug,
                    alias_entity_id,
                ],
            )?;
            conn.execute(
                "DELETE FROM kg_vectors
                 WHERE bot_slug = ?1 AND target_kind = 'entity' AND target_id = ?2",
                params![bot_slug, alias_entity_id],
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
        let (pred_name, dom_type, rng_type, is_functional, is_acyclic, max_cardinality): (
            String,
            Option<String>,
            Option<String>,
            i64,
            i64,
            Option<i64>,
        ) = self
            .conn
            .query_row(
                "SELECT name, domain_type_id, range_type_id, is_functional, is_acyclic, max_cardinality
                 FROM ontology_predicates WHERE id = ?1 AND bot_slug = ?2 AND status != 'deprecated'",
                params![predicate_id, bot_slug],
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
            )
            .optional()?
            .ok_or_else(|| KgError::NotFound(format!("predicate '{predicate_id}'")))?;
        if !can_write_policy_predicate(tier, &pred_name) {
            return Err(KgError::PolicyRejected(format!(
                "provenance tier '{}' cannot write policy/permission predicate '{pred_name}'",
                tier.as_str()
            )));
        }
        let clean_evidence: String = redact_and_collapse_single_line(evidence)
            .chars()
            .take(512)
            .collect();
        if self.contains_active_tombstone(bot_slug, &clean_evidence)? {
            return Err(KgError::Tombstoned(
                "relation evidence matches tombstone".into(),
            ));
        }
        let conf_bps = cap_confidence_bps(tier, raw_confidence_bps);
        let confidence = f64::from(conf_bps) / 10_000.0;
        let ts = now_iso();
        let rel_id = format!("rel-{}", random_hex(6)?);

        self.with_immediate("sp_kg_relation", |conn| {
            // M16: Enforce strict bot isolation on src and dst entities.
            let (src_bot, src_type): (String, String) = conn
                .query_row(
                    "SELECT bot_slug, entity_type_id FROM kg_entities WHERE id = ?1 AND tombstoned_at IS NULL",
                    params![src_entity_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| KgError::NotFound(format!("source entity '{src_entity_id}'")))?;
            let (dst_bot, dst_type): (String, String) = conn
                .query_row(
                    "SELECT bot_slug, entity_type_id FROM kg_entities WHERE id = ?1 AND tombstoned_at IS NULL",
                    params![dst_entity_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| KgError::NotFound(format!("target entity '{dst_entity_id}'")))?;
            if src_bot != bot_slug || dst_bot != bot_slug {
                return Err(KgError::PolicyRejected(format!(
                    "cross-bot relation forbidden (bot='{bot_slug}', src='{src_bot}', dst='{dst_bot}')"
                )));
            }

            // M7: Enforce predicate domain/range on write.
            if dom_type.is_some() || rng_type.is_some() {
                let parents = load_type_parents(conn, bot_slug)?;
                if let Some(want_dom) = dom_type.as_deref() {
                    if !is_subtype_of(&src_type, want_dom, &parents) {
                        return Err(KgError::PolicyRejected(format!(
                            "predicate '{pred_name}' domain violation: src type '{src_type}' not subtype of '{want_dom}'"
                        )));
                    }
                }
                if let Some(want_rng) = rng_type.as_deref() {
                    if !is_subtype_of(&dst_type, want_rng, &parents) {
                        return Err(KgError::PolicyRejected(format!(
                            "predicate '{pred_name}' range violation: dst type '{dst_type}' not subtype of '{want_rng}'"
                        )));
                    }
                }
            }

            // M7: Enforce `is_acyclic` on write via bounded BFS from dst -> src (fail-closed at 4096 nodes).
            const MAX_ACYCLIC_BFS_NODES: usize = 4096;
            if is_acyclic != 0 {
                if src_entity_id == dst_entity_id {
                    return Err(KgError::CycleDetected(format!(
                        "self-loop forbidden on acyclic predicate '{pred_name}'"
                    )));
                }
                let mut visited = BTreeSet::new();
                let mut queue = VecDeque::new();
                queue.push_back(dst_entity_id.to_string());
                visited.insert(dst_entity_id.to_string());
                while let Some(cur) = queue.pop_front() {
                    let mut stmt = conn.prepare(
                        "SELECT dst_entity_id FROM kg_relations
                         WHERE bot_slug = ?1 AND predicate_id = ?2 AND src_entity_id = ?3
                           AND tombstoned_at IS NULL AND retracted_at IS NULL",
                    )?;
                    let nexts: Vec<String> = stmt
                        .query_map(params![bot_slug, predicate_id, cur], |r| r.get(0))?
                        .collect::<Result<Vec<_>, _>>()?;
                    for nxt in nexts {
                        if nxt == src_entity_id {
                            return Err(KgError::CycleDetected(format!(
                                "adding relation creates cycle on acyclic predicate '{pred_name}'"
                            )));
                        }
                        if visited.insert(nxt.clone()) {
                            if visited.len() > MAX_ACYCLIC_BFS_NODES {
                                return Err(KgError::CycleDetected(format!(
                                    "acyclic BFS exceeded {MAX_ACYCLIC_BFS_NODES} nodes on predicate '{pred_name}' (fail-closed)"
                                )));
                            }
                            queue.push_back(nxt);
                        }
                    }
                }
            }

            if is_functional == 0 {
                if let Some(raw_limit) = max_cardinality {
                    let Ok(limit) = usize::try_from(raw_limit) else {
                        return Err(KgError::PolicyRejected(format!(
                            "predicate '{pred_name}' has invalid negative max_cardinality ({raw_limit})"
                        )));
                    };
                    let mut stmt = conn.prepare(
                        "SELECT dst_entity_id, valid_from, valid_to
                         FROM kg_relations
                         WHERE bot_slug = ?1 AND src_entity_id = ?2 AND predicate_id = ?3
                           AND tombstoned_at IS NULL AND retracted_at IS NULL",
                    )?;
                    let mut overlapping_dsts = BTreeSet::new();
                    let rows =
                        stmt.query_map(params![bot_slug, src_entity_id, predicate_id], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, Option<String>>(1)?,
                                r.get::<_, Option<String>>(2)?,
                            ))
                        })?;
                    for row in rows {
                        let (edst, evf, evt) = row?;
                        if windows_overlap(valid_from, valid_to, evf.as_deref(), evt.as_deref()) {
                            overlapping_dsts.insert(edst);
                        }
                    }
                    overlapping_dsts.insert(dst_entity_id.to_string());
                    if overlapping_dsts.len() > limit {
                        return Err(KgError::PolicyRejected(format!(
                            "predicate '{pred_name}' max_cardinality ({limit}) exceeded for src '{src_entity_id}'"
                        )));
                    }
                }
            }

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
                    "SELECT id, dst_entity_id, valid_from, valid_to, contradiction_group, provenance_tier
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
                            r.get::<_, String>(5)?,
                        ))
                    })?;
                for item in existing {
                    let (eid, edst, evf, evt, ecg, etier_s) = item?;
                    if edst == dst_entity_id {
                        continue;
                    }
                    if windows_overlap(valid_from, valid_to, evf.as_deref(), evt.as_deref()) {
                        let existing_tier = parse_provenance_tier(&etier_s);
                        if tier < existing_tier {
                            return Err(KgError::PolicyRejected(format!(
                                "provenance tier '{}' cannot contradict higher-trust '{}' relation on functional predicate '{pred_name}'",
                                tier.as_str(),
                                existing_tier.as_str()
                            )));
                        }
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
                    provenance_tier, confidence, weight, contradiction_group, evidence_snippet
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13, ?14)",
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
                    tier.as_str(),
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

    /// Cross-tier cascade forget inside `kg.db`: deletes matching episodes, relations,
    /// entities (trigger syncs `kg_fts`), vectors, ontology types/predicates/snapshots,
    /// episodic turns (trigger syncs `episodic_fts`), tool recall (`cmd` & `raw_blob`),
    /// L2 cache, shadow log, skill descriptions/transitions, and code chunks STRICTLY
    /// scoped to `bot_slug` using exact Rust matching (zero unescaped SQL LIKE wildcards).
    /// Records the 14-day hashed tombstone after freeing rows so forget succeeds near quota.
    pub fn forget_by_normalized_key(
        &self,
        bot_slug: &str,
        norm_key: &str,
    ) -> Result<ForgetKgReport, KgError> {
        let norm = normalize_memory_fact(norm_key);
        if norm.is_empty() {
            return Err(KgError::InvalidArg("normalized key cannot be empty".into()));
        }
        let mut report = ForgetKgReport::default();

        self.with_immediate("sp_kg_forget_cascade", |conn| {
            let key_hash = tombstone_key_hash(&norm);
            let ts = now_iso();
            let expires_at_ms = now_ms().saturating_add(TOMBSTONE_TTL_MS);
            report.tombstone_key_hash = key_hash.clone();

            // 1. Episodes matching normalized_key, source_ref, or excerpt (strict bot_slug scope).
            let ep_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, normalized_key, source_ref, excerpt FROM kg_episodes WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, nk, sref, ex) = row?;
                    if nk == norm
                        || text_matches_forgotten_key(&nk, &norm)
                        || text_matches_forgotten_key(&sref, &norm)
                        || text_matches_forgotten_key(&ex, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            let ep_set: BTreeSet<&str> = ep_ids.iter().map(String::as_str).collect();

            // 2. Entities matching canonical_name, normalized_name, aliases, summary, attributes, or matched episode.
            let all_ent_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, canonical_name, normalized_name, aliases_text, summary, attributes_json, provenance_id
                     FROM kg_entities WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<String>>(6)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, cname, nname, atext, summ, attr, prov) = row?;
                    if nname == norm
                        || text_matches_forgotten_key(&cname, &norm)
                        || text_matches_forgotten_key(&nname, &norm)
                        || text_matches_forgotten_key(&atext, &norm)
                        || text_matches_forgotten_key(&summ, &norm)
                        || text_matches_forgotten_key(&attr, &norm)
                        || prov.as_deref().is_some_and(|p| ep_set.contains(p))
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            let ent_set: BTreeSet<&str> = all_ent_ids.iter().map(String::as_str).collect();

            // 3. Matching ontology types and predicates for this bot.
            let bad_type_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, name, aliases_json FROM ontology_types WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, name, aliases) = row?;
                    if text_matches_forgotten_key(&name, &norm)
                        || text_matches_forgotten_key(&aliases, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            let bad_pred_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, name, aliases_json FROM ontology_predicates WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, name, aliases) = row?;
                    if text_matches_forgotten_key(&name, &norm)
                        || text_matches_forgotten_key(&aliases, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            let bad_pred_set: BTreeSet<&str> = bad_pred_ids.iter().map(String::as_str).collect();

            // 4. Delete matching relations (by episode, entity, predicate, evidence, or contradiction_group).
            let rel_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, src_entity_id, dst_entity_id, predicate_id, provenance_id, contradiction_group, evidence_snippet
                     FROM kg_relations WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, src, dst, pid, prov, cg, ev) = row?;
                    if ent_set.contains(src.as_str())
                        || ent_set.contains(dst.as_str())
                        || bad_pred_set.contains(pid.as_str())
                        || prov.as_deref().is_some_and(|p| ep_set.contains(p))
                        || cg.as_deref().is_some_and(|c| text_matches_forgotten_key(c, &norm))
                        || text_matches_forgotten_key(&ev, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            for rid in &rel_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'relation' AND target_id = ?2",
                    params![bot_slug, rid],
                )?;
                report.relations_deleted += conn.execute(
                    "DELETE FROM kg_relations WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, rid],
                )?;
            }

            // 5. Delete matching entities (trigger `trg_kg_entities_ad` removes from `kg_fts`).
            for ent_id in &all_ent_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'entity' AND target_id = ?2",
                    params![bot_slug, ent_id],
                )?;
                report.entities_deleted += conn.execute(
                    "DELETE FROM kg_entities WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, ent_id],
                )?;
            }

            // 6. Delete matching ontology types, predicates, snapshots, and scrub version labels.
            if !bad_type_ids.is_empty() {
                let fallback_type: Option<String> = conn
                    .query_row(
                        "SELECT id FROM ontology_types WHERE bot_slug = ?1 AND name = 'Entity' LIMIT 1",
                        params![bot_slug],
                        |r| r.get(0),
                    )
                    .optional()?;
                for tid in &bad_type_ids {
                    if let Some(ref ft) = fallback_type {
                        if ft != tid {
                            conn.execute(
                                "UPDATE kg_entities SET entity_type_id = ?1 WHERE bot_slug = ?2 AND entity_type_id = ?3",
                                params![ft, bot_slug, tid],
                            )?;
                        } else {
                            conn.execute(
                                "DELETE FROM kg_entities WHERE bot_slug = ?1 AND entity_type_id = ?2",
                                params![bot_slug, tid],
                            )?;
                        }
                    } else {
                        conn.execute(
                            "DELETE FROM kg_entities WHERE bot_slug = ?1 AND entity_type_id = ?2",
                            params![bot_slug, tid],
                        )?;
                    }
                    conn.execute(
                        "UPDATE ontology_types SET parent_type_id = NULL WHERE bot_slug = ?1 AND parent_type_id = ?2",
                        params![bot_slug, tid],
                    )?;
                    conn.execute(
                        "UPDATE ontology_types SET merged_into_id = NULL WHERE bot_slug = ?1 AND merged_into_id = ?2",
                        params![bot_slug, tid],
                    )?;
                    conn.execute(
                        "UPDATE ontology_predicates SET domain_type_id = NULL WHERE bot_slug = ?1 AND domain_type_id = ?2",
                        params![bot_slug, tid],
                    )?;
                    conn.execute(
                        "UPDATE ontology_predicates SET range_type_id = NULL WHERE bot_slug = ?1 AND range_type_id = ?2",
                        params![bot_slug, tid],
                    )?;
                    conn.execute(
                        "DELETE FROM ontology_types WHERE bot_slug = ?1 AND id = ?2",
                        params![bot_slug, tid],
                    )?;
                }
            }
            for pid in &bad_pred_ids {
                conn.execute(
                    "UPDATE ontology_predicates SET parent_pred_id = NULL WHERE bot_slug = ?1 AND parent_pred_id = ?2",
                    params![bot_slug, pid],
                )?;
                conn.execute(
                    "UPDATE ontology_predicates SET inverse_pred_id = NULL WHERE bot_slug = ?1 AND inverse_pred_id = ?2",
                    params![bot_slug, pid],
                )?;
                conn.execute(
                    "UPDATE ontology_predicates SET merged_into_id = NULL WHERE bot_slug = ?1 AND merged_into_id = ?2",
                    params![bot_slug, pid],
                )?;
                conn.execute(
                    "DELETE FROM ontology_predicates WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, pid],
                )?;
            }
            let snap_vers: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT version, snapshot_json, diff_from_parent_json, COALESCE(turtle_projection, '')
                     FROM ontology_snapshots WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (ver, sj, dj, tp) = row?;
                    if text_matches_forgotten_key(&sj, &norm)
                        || text_matches_forgotten_key(&dj, &norm)
                        || text_matches_forgotten_key(&tp, &norm)
                    {
                        matched.push(ver);
                    }
                }
                matched
            };
            for ver in snap_vers {
                conn.execute(
                    "DELETE FROM ontology_snapshots WHERE bot_slug = ?1 AND version = ?2",
                    params![bot_slug, ver],
                )?;
            }
            let label_vers: Vec<(i64, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT version, label FROM ontology_versions WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (ver, lbl) = row?;
                    if text_matches_forgotten_key(&lbl, &norm) {
                        matched.push((ver, lbl));
                    }
                }
                matched
            };
            for (ver, _) in label_vers {
                conn.execute(
                    "UPDATE ontology_versions SET label = ?1 WHERE bot_slug = ?2 AND version = ?3",
                    params![format!("forgotten-v{ver}"), bot_slug, ver],
                )?;
            }

            // 7. Delete matching episodes.
            for eid in &ep_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'episode' AND target_id = ?2",
                    params![bot_slug, eid],
                )?;
                report.episodes_deleted += conn.execute(
                    "DELETE FROM kg_episodes WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, eid],
                )?;
            }

            // 8. Episodic turns (trigger `trg_episodic_turns_ad` cleans `episodic_fts`), strictly scoped.
            let turn_ids: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT id, content_redacted FROM episodic_turns WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, txt) = row?;
                    if text_matches_forgotten_key(&txt, &norm) {
                        matched.push(id);
                    }
                }
                matched
            };
            for tid in turn_ids {
                report.episodic_turns_deleted += conn.execute(
                    "DELETE FROM episodic_turns WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, tid],
                )?;
            }

            // 9. Tool recall (`cmd` + `raw_blob`), L2 cache, shadow log — strictly scoped to `bot_slug`.
            let recall_hashes: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT hash, cmd, raw_blob FROM tool_output_recall WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (h, cmd, blob) = row?;
                    let body = String::from_utf8_lossy(&blob);
                    if text_matches_forgotten_key(&cmd, &norm)
                        || text_matches_forgotten_key(&body, &norm)
                    {
                        matched.push(h);
                    }
                }
                matched
            };
            for h in recall_hashes {
                report.tool_recalls_deleted += conn.execute(
                    "DELETE FROM tool_output_recall WHERE bot_slug = ?1 AND hash = ?2",
                    params![bot_slug, h],
                )?;
            }

            let cache_keys: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT cache_key, response_json FROM jev_cache WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (ck, rj) = row?;
                    if text_matches_forgotten_key(&rj, &norm) {
                        matched.push(ck);
                    }
                }
                matched
            };
            for ck in cache_keys {
                report.cache_entries_deleted += conn.execute(
                    "DELETE FROM jev_cache WHERE bot_slug = ?1 AND cache_key = ?2",
                    params![bot_slug, ck],
                )?;
            }

            let shadow_ids: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT id, baseline_choice, jev_choice FROM jev_shadow_log WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, bc, jc) = row?;
                    if text_matches_forgotten_key(&bc, &norm)
                        || text_matches_forgotten_key(&jc, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            for sid in shadow_ids {
                conn.execute(
                    "DELETE FROM jev_shadow_log WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, sid],
                )?;
            }

            // 10. Skill registry description (trigger `trg_skill_registry_au` scrubs `skill_catalog_fts`) + transitions.
            let skill_rows: Vec<(String, String, String, Option<String>)> = {
                let mut stmt = conn.prepare(
                    "SELECT id, name, description, derived_from_key_hash FROM skill_registry WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for (sid, sname, sdesc, dhash) in skill_rows {
                if dhash.as_deref() == Some(key_hash.as_str())
                    || text_matches_forgotten_key(&sdesc, &norm)
                    || text_matches_forgotten_key(&sname, &norm)
                {
                    conn.execute(
                        "UPDATE skill_registry SET description = '[forgotten]' WHERE bot_slug = ?1 AND id = ?2",
                        params![bot_slug, sid],
                    )?;
                }
                let bad_tr: Vec<i64> = {
                    let mut stmt = conn.prepare(
                        "SELECT id, reason FROM skill_transitions WHERE skill_id = ?1",
                    )?;
                    let rows = stmt.query_map(params![sid], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                    })?;
                    let mut m = Vec::new();
                    for r in rows {
                        let (tr_id, reason) = r?;
                        if text_matches_forgotten_key(&reason, &norm) {
                            m.push(tr_id);
                        }
                    }
                    m
                };
                for tr_id in bad_tr {
                    conn.execute(
                        "UPDATE skill_transitions SET reason = '[forgotten]' WHERE id = ?1",
                        params![tr_id],
                    )?;
                }
            }

            // 11. Code chunks (trigger `trg_code_chunks_ad` scrubs `code_chunks_fts`), strictly scoped to `bot_slug`.
            let chunk_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, symbol_name, content_redacted FROM code_chunks WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, sym, body) = row?;
                    if text_matches_forgotten_key(&sym, &norm)
                        || text_matches_forgotten_key(&body, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            for cid in chunk_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'code_chunk' AND target_id = ?2",
                    params![bot_slug, cid],
                )?;
                conn.execute(
                    "DELETE FROM code_chunks WHERE bot_slug = ?1 AND id = ?2",
                    params![bot_slug, cid],
                )?;
            }

            // 11b. Scrub Tier 2 `bot_memory_blocks` for `bot_slug`.
            let block_rows: Vec<(String, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT block_key, content FROM bot_memory_blocks WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![bot_slug], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for (bkey, content) in block_rows {
                if text_matches_forgotten_key(&content, &norm) {
                    let kept: Vec<&str> = content
                        .lines()
                        .filter(|line| !text_matches_forgotten_key(line, &norm))
                        .collect();
                    let next = kept.join("\n");
                    if next != content {
                        conn.execute(
                            "UPDATE bot_memory_blocks
                             SET content = ?1, version = version + 1, updated_at = ?2
                             WHERE bot_slug = ?3 AND block_key = ?4",
                            params![next, ts, bot_slug, bkey],
                        )?;
                        report.memory_blocks_scrubbed += 1;
                    }
                }
            }

            // 11c. Scrub matching Tier 3 `__central__` entities & `central_promotion_log` entries.
            let central_slug = jeo_bot_policy::RESERVED_CENTRAL_BOT_SLUG;
            let central_ent_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, canonical_name, normalized_name, aliases_text, summary
                     FROM kg_entities WHERE bot_slug = ?1",
                )?;
                let rows = stmt.query_map(params![central_slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (id, cname, nname, atext, summ) = row?;
                    if nname == norm
                        || text_matches_forgotten_key(&cname, &norm)
                        || text_matches_forgotten_key(&nname, &norm)
                        || text_matches_forgotten_key(&atext, &norm)
                        || text_matches_forgotten_key(&summ, &norm)
                    {
                        matched.push(id);
                    }
                }
                matched
            };
            let central_set: BTreeSet<&str> = central_ent_ids.iter().map(String::as_str).collect();
            for cid in &central_ent_ids {
                report.vectors_deleted += conn.execute(
                    "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'entity' AND target_id = ?2",
                    params![central_slug, cid],
                )?;
                report.central_entities_deleted += conn.execute(
                    "DELETE FROM kg_entities WHERE bot_slug = ?1 AND id = ?2",
                    params![central_slug, cid],
                )?;
            }
            if !central_ent_ids.is_empty() {
                let (c_key_hash, c_tok_hash, c_tok_count, c_allow_sub) =
                    tombstone_descriptor(&norm);
                conn.execute(
                    "INSERT INTO kg_tombstones(bot_slug, key_hash, token_hash, token_count, allow_subspan_match, expires_at_ms, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(bot_slug, key_hash) DO UPDATE SET
                       token_hash = excluded.token_hash,
                       token_count = excluded.token_count,
                       allow_subspan_match = excluded.allow_subspan_match,
                       expires_at_ms = excluded.expires_at_ms",
                    params![
                        central_slug,
                        c_key_hash,
                        c_tok_hash,
                        c_tok_count,
                        c_allow_sub,
                        expires_at_ms,
                        ts
                    ],
                )?;
            }

            let promo_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id, central_entity_id, superseded_entity_id
                     FROM central_promotion_log",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })?;
                let mut matched = Vec::new();
                for row in rows {
                    let (pid, cent_id, sup_id) = row?;
                    let matches_central = central_set.contains(cent_id.as_str())
                        || sup_id.as_deref().is_some_and(|s| central_set.contains(s));
                    if matches_central {
                        matched.push(pid);
                    }
                }
                matched
            };
            for pid in promo_ids {
                report.promotion_logs_deleted += conn.execute(
                    "DELETE FROM central_promotion_log WHERE id = ?1",
                    params![pid],
                )?;
            }

            // 12. Record 14-day hashed tombstone AFTER deleting rows (preserves page headroom near quota).
            let (desc_key_hash, token_hash, token_count, allow_subspan) =
                tombstone_descriptor(&norm);
            conn.execute(
                "INSERT INTO kg_tombstones(bot_slug, key_hash, token_hash, token_count, allow_subspan_match, expires_at_ms, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(bot_slug, key_hash) DO UPDATE SET
                   token_hash = excluded.token_hash,
                   token_count = excluded.token_count,
                   allow_subspan_match = excluded.allow_subspan_match,
                   expires_at_ms = excluded.expires_at_ms",
                params![
                    bot_slug,
                    desc_key_hash,
                    token_hash,
                    token_count,
                    allow_subspan,
                    expires_at_ms,
                    ts
                ],
            )?;

            conn.execute_batch(
                "INSERT INTO kg_fts(kg_fts) VALUES('optimize');
                 INSERT INTO episodic_fts(episodic_fts) VALUES('optimize');
                 INSERT INTO skill_catalog_fts(skill_catalog_fts) VALUES('optimize');
                 INSERT INTO code_chunks_fts(code_chunks_fts) VALUES('optimize');",
            )?;
            Ok(())
        })?;

        let _ = self.conn.execute_batch("PRAGMA incremental_vacuum;");
        report.wal_checkpoint_clean = self.try_checkpoint_truncate_or_mark_pending()?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h7_m1_l3_provenance_monotonicity_and_multiline_secret_redaction() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, rel_pred) = db.ensure_bootstrap_ontology("sec").unwrap();

        // H7: entity provenance monotonicity.
        let ep_ud = db
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "owner",
                "owner-fact",
                "owner truth",
            )
            .unwrap();
        let owner_entity = db
            .upsert_entity(
                "sec",
                "OwnerFact",
                &ty,
                "owner truth",
                &["primary".into()],
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep_ud.id),
            )
            .unwrap();

        for lower in [
            ProvenanceTier::Untrusted,
            ProvenanceTier::ModelInferred,
            ProvenanceTier::ExternalTool,
            ProvenanceTier::ChannelVerified,
            ProvenanceTier::LocalWorkspace,
        ] {
            let res = db.upsert_entity(
                "sec",
                "OwnerFact",
                &ty,
                "forged lower summary",
                &[],
                9500,
                lower,
                None,
            );
            assert!(
                matches!(res, Err(KgError::PolicyRejected(_))),
                "expected PolicyRejected for tier {lower:?}, got {res:?}"
            );
        }

        let (stored_summary, stored_tier): (String, String) = db
            .conn
            .query_row(
                "SELECT summary, provenance_tier FROM kg_entities WHERE id = ?1",
                params![owner_entity.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored_summary, "owner truth");
        assert_eq!(stored_tier, "user_direct");

        // H7: functional relation provenance monotonicity.
        let func_pred = db
            .add_ontology_predicate(
                "sec",
                "primary_region",
                None,
                None,
                false,
                false,
                true,
                false,
                None,
            )
            .unwrap();
        let seoul = db
            .upsert_entity(
                "sec",
                "Seoul",
                &ty,
                "primary region",
                &[],
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep_ud.id),
            )
            .unwrap();
        let evil_region = db
            .upsert_entity(
                "sec",
                "EvilRegion",
                &ty,
                "untrusted region",
                &[],
                5000,
                ProvenanceTier::Untrusted,
                None,
            )
            .unwrap();
        db.upsert_relation(
            "sec",
            &owner_entity.id,
            &func_pred,
            &seoul.id,
            Some("2026-01-01T00:00:00Z"),
            None,
            9500,
            ProvenanceTier::UserDirect,
            Some(&ep_ud.id),
            "owner set region",
        )
        .unwrap();
        let rel_res = db.upsert_relation(
            "sec",
            &owner_entity.id,
            &func_pred,
            &evil_region.id,
            Some("2026-02-01T00:00:00Z"),
            None,
            5000,
            ProvenanceTier::Untrusted,
            None,
            "untrusted override",
        );
        assert!(matches!(rel_res, Err(KgError::PolicyRejected(_))));

        // M1 + L3: multiline and Korean secret redaction across episode, entity, and relation.
        let ep_secret = db
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "password:\nDUMMY_SRCREF_99",
                "password=DUMMY_NORMKEY_99",
                "Authorization:\nBearer\nDUMMY_BEARER_99\n비밀번호:\nDUMMY_KOPASS_99\n암호=DUMMY_KOENC_99\nsafe line",
            )
            .unwrap();
        for needle in [
            "DUMMY_NORMKEY_99",
            "DUMMY_SRCREF_99",
            "DUMMY_BEARER_99",
            "DUMMY_KOPASS_99",
            "DUMMY_KOENC_99",
        ] {
            let needle_lc = needle.to_lowercase();
            assert!(!ep_secret.normalized_key.to_lowercase().contains(&needle_lc));
            assert!(!ep_secret.source_ref.to_lowercase().contains(&needle_lc));
            assert!(!ep_secret.excerpt.to_lowercase().contains(&needle_lc));
        }
        assert!(ep_secret.excerpt.contains("safe line"));

        let (db_norm, db_ref, db_excerpt): (String, String, String) = db
            .conn
            .query_row(
                "SELECT normalized_key, source_ref, excerpt FROM kg_episodes WHERE id = ?1",
                params![ep_secret.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        for needle in [
            "DUMMY_NORMKEY_99",
            "DUMMY_SRCREF_99",
            "DUMMY_BEARER_99",
            "DUMMY_KOPASS_99",
            "DUMMY_KOENC_99",
        ] {
            let needle_lc = needle.to_lowercase();
            assert!(!db_norm.to_lowercase().contains(&needle_lc));
            assert!(!db_ref.to_lowercase().contains(&needle_lc));
            assert!(!db_excerpt.to_lowercase().contains(&needle_lc));
        }

        let ent_secret = db
            .upsert_entity(
                "sec",
                "SecretEnt",
                &ty,
                "password:\nDUMMY_ENTSUM_99\nkept note",
                &["비밀번호: DUMMY_KOPASS_99".into()],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep_secret.id),
            )
            .unwrap();
        assert!(!ent_secret
            .summary
            .to_lowercase()
            .contains(&"DUMMY_ENTSUM_99".to_lowercase()));
        assert!(ent_secret.summary.contains("kept note"));
        assert!(ent_secret
            .aliases
            .iter()
            .all(|a| !a.to_lowercase().contains(&"DUMMY_KOPASS_99".to_lowercase())));

        let (db_ent_name, db_ent_aliases, db_ent_summary): (String, String, String) = db
            .conn
            .query_row(
                "SELECT canonical_name, aliases_json, summary FROM kg_entities WHERE id = ?1",
                params![ent_secret.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        for needle in ["DUMMY_ENTSUM_99", "DUMMY_KOPASS_99"] {
            let needle_lc = needle.to_lowercase();
            assert!(!db_ent_name.to_lowercase().contains(&needle_lc));
            assert!(!db_ent_aliases.to_lowercase().contains(&needle_lc));
            assert!(!db_ent_summary.to_lowercase().contains(&needle_lc));
        }

        let rel_secret = db
            .upsert_relation(
                "sec",
                &owner_entity.id,
                &rel_pred,
                &ent_secret.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep_secret.id),
                "Authorization:\nBearer\nDUMMY_RELEVID_99",
            )
            .unwrap();
        assert!(!rel_secret
            .evidence_snippet
            .to_lowercase()
            .contains(&"DUMMY_RELEVID_99".to_lowercase()));
        let db_rel_ev: String = db
            .conn
            .query_row(
                "SELECT evidence_snippet FROM kg_relations WHERE id = ?1",
                params![rel_secret.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!db_rel_ev
            .to_lowercase()
            .contains(&"DUMMY_RELEVID_99".to_lowercase()));
    }

    #[test]
    fn r2_m2_tombstone_blocks_variants_long_phrases_and_allows_unrelated_common_word() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, _) = db.ensure_bootstrap_ontology("sec").unwrap();

        let _ = db.forget_by_normalized_key("sec", "GIRAFFE77").unwrap();
        let long_pad = "word ".repeat(150);
        for variant in [
            "\"GIRAFFE77\"",
            "GIRAFFE77.",
            "code=GIRAFFE77",
            "GIRAFFE77은 비밀",
            "금고 암호는 GIRAFFE77입니다",
            "GIRAFFE77이에요",
            "GIRAFFE77까지",
            "GIRAFFE77인가요",
            &format!("{long_pad}GIRAFFE77"),
        ] {
            assert!(
                matches!(
                    db.ingest_episode("sec", "turn", ProvenanceTier::UserDirect, "u", "", variant),
                    Err(KgError::Tombstoned(_))
                ),
                "expected tombstone block for variant: {variant}"
            );
            assert!(
                matches!(
                    db.record_episodic_turn("sec", "s", "user", variant),
                    Err(KgError::Tombstoned(_))
                ),
                "expected episodic tombstone block for variant: {variant}"
            );
        }

        let long_phrase = "one two three four five six seven eight nine ten";
        let _ = db.forget_by_normalized_key("sec", long_phrase).unwrap();
        assert!(matches!(
            db.ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "u",
                "",
                &format!("prefix {long_phrase} suffix")
            ),
            Err(KgError::Tombstoned(_))
        ));
        assert!(matches!(
            db.record_episodic_turn(
                "sec",
                "s",
                "user",
                &format!("{long_pad}{long_phrase} trailing")
            ),
            Err(KgError::Tombstoned(_))
        ));

        let _ = db.forget_by_normalized_key("sec", "deploy").unwrap();
        assert!(matches!(
            db.ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "u",
                "",
                "deploy."
            ),
            Err(KgError::Tombstoned(_))
        ));
        let ok_ep = db
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "u",
                "",
                "deploy window is Tuesday 9am",
            )
            .expect("common word tombstone must not block unrelated longer fact");
        assert!(db
            .upsert_entity(
                "sec",
                "Deploy Window",
                &ty,
                "deploy window is Tuesday 9am",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ok_ep.id),
            )
            .is_ok());
        assert!(db
            .record_episodic_turn("sec", "s", "user", "deploy window is Tuesday 9am")
            .is_ok());

        // R3-M1: Hangul key followed by copula or extended particle.
        let _ = db.forget_by_normalized_key("sec", "서울역").unwrap();
        for ko_var in ["서울역입니다", "서울역까지"] {
            assert!(
                matches!(
                    db.ingest_episode("sec", "turn", ProvenanceTier::UserDirect, "u", "", ko_var),
                    Err(KgError::Tombstoned(_))
                ),
                "expected tombstone block for Korean variant: {ko_var}"
            );
        }
    }

    #[test]
    fn r2_m7_merge_entity_alias_enforces_provenance_monotonicity() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, _) = db.ensure_bootstrap_ontology("sec").unwrap();
        let ep_ud = db
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "owner",
                "dt-owner",
                "deploy target prod",
            )
            .unwrap();
        let owner_ent = db
            .upsert_entity(
                "sec",
                "Deploy Target",
                &ty,
                "prod cluster",
                &[],
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep_ud.id),
            )
            .unwrap();
        let untrusted_ent = db
            .upsert_entity(
                "sec",
                "Untrusted Target",
                &ty,
                "evil cluster",
                &[],
                5000,
                ProvenanceTier::Untrusted,
                None,
            )
            .unwrap();

        let err = db.merge_entity_alias("sec", &owner_ent.id, &untrusted_ent.id, 0.99);
        assert!(
            matches!(err, Err(KgError::PolicyRejected(_))),
            "expected PolicyRejected redirecting UserDirect into Untrusted, got {err:?}"
        );
        let redirect: Option<String> = db
            .conn
            .query_row(
                "SELECT canonical_redirect_id FROM kg_entities WHERE id = ?1",
                params![owner_ent.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(redirect.is_none());

        // R3-L5: Untrusted entity citing a UserDirect owner episode must STILL not receive UserDirect redirect.
        let untrusted_citing_owner_ep = db
            .upsert_entity(
                "sec",
                "Untrusted Citing Owner",
                &ty,
                "evil citing owner ep",
                &[],
                5000,
                ProvenanceTier::Untrusted,
                Some(&ep_ud.id),
            )
            .unwrap();
        let err_cited =
            db.merge_entity_alias("sec", &owner_ent.id, &untrusted_citing_owner_ep.id, 0.99);
        assert!(
            matches!(err_cited, Err(KgError::PolicyRejected(_))),
            "expected PolicyRejected when Untrusted target cites owner episode, got {err_cited:?}"
        );

        assert!(db
            .merge_entity_alias("sec", &untrusted_ent.id, &owner_ent.id, 0.99)
            .unwrap());
    }

    #[test]
    fn r2_m4_quota_evicts_assistant_replies_and_preserves_owner_facts() {
        let db = KgDb::open_in_memory_with_max_pages(300).unwrap();
        let (_, ty, _) = db.ensure_bootstrap_ontology("sec").unwrap();
        let pad = "replytext ".repeat(140);
        for i in 0..320 {
            let _ = db
                .ingest_episode(
                    "sec",
                    "turn",
                    ProvenanceTier::ModelInferred,
                    "ask",
                    "",
                    &format!("assistant-reply-{i} {pad}"),
                )
                .expect("model_inferred assistant reply should evict old replies under quota");
        }
        let owner_ep = db
            .ingest_episode(
                "sec",
                "memory",
                ProvenanceTier::UserDirect,
                "memory:user",
                "owner-survives-quota",
                "Owner prefers concise Rust diffs",
            )
            .expect("owner episode must succeed after 320 assistant replies");
        assert!(db
            .upsert_entity(
                "sec",
                "Owner Preference",
                &ty,
                "Owner prefers concise Rust diffs",
                &[],
                9500,
                ProvenanceTier::UserDirect,
                Some(&owner_ep.id),
            )
            .is_ok());
        assert!(db
            .record_episodic_turn("sec", "ask", "user", "fresh user turn after quota pressure")
            .is_ok());
    }

    #[test]
    fn merge_entity_alias_repoints_relations_and_removes_stale_vectors() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, pr) = db.ensure_bootstrap_ontology("sec").unwrap();
        let ep = db
            .ingest_episode("sec", "turn", ProvenanceTier::UserDirect, "u", "m1", "ep")
            .unwrap();
        let canon = db
            .upsert_entity(
                "sec",
                "CanonicalSvc",
                &ty,
                "canon",
                &[],
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let alias = db
            .upsert_entity(
                "sec",
                "AliasSvc",
                &ty,
                "alias",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let peer = db
            .upsert_entity(
                "sec",
                "PeerSvc",
                &ty,
                "peer",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        db.upsert_vector(
            "entity",
            &alias.id,
            "sec",
            "hash-ngram-v1",
            &[0.5, 0.5],
            "h1",
        )
        .unwrap();
        db.upsert_vector(
            "entity",
            &canon.id,
            "sec",
            "hash-ngram-v1",
            &[0.6, 0.8],
            "h2",
        )
        .unwrap();

        let r_out = db
            .upsert_relation(
                "sec",
                &alias.id,
                &pr,
                &peer.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "out",
            )
            .unwrap();
        let r_in = db
            .upsert_relation(
                "sec",
                &peer.id,
                &pr,
                &alias.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "in",
            )
            .unwrap();
        let r_link = db
            .upsert_relation(
                "sec",
                &alias.id,
                &pr,
                &canon.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "link",
            )
            .unwrap();

        assert!(db
            .merge_entity_alias("sec", &alias.id, &canon.id, 0.96)
            .unwrap());

        let (s1, d1): (String, String) = db
            .conn
            .query_row(
                "SELECT src_entity_id, dst_entity_id FROM kg_relations WHERE id = ?1",
                params![r_out.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((s1, d1), (canon.id.clone(), peer.id.clone()));

        let (s2, d2): (String, String) = db
            .conn
            .query_row(
                "SELECT src_entity_id, dst_entity_id FROM kg_relations WHERE id = ?1",
                params![r_in.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((s2, d2), (peer.id.clone(), canon.id.clone()));

        let link_exists: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_relations WHERE id = ?1",
                params![r_link.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(link_exists, 0, "direct alias->canon edge must be deleted");

        let alias_vecs: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_vectors WHERE target_id = ?1",
                params![alias.id],
                |r| r.get(0),
            )
            .unwrap();
        let canon_vecs: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_vectors WHERE target_id = ?1",
                params![canon.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alias_vecs, 0);
        assert_eq!(canon_vecs, 1);
    }

    #[test]
    fn merge_entity_alias_enforces_functional_and_dedups_colliding_edges() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, pr) = db.ensure_bootstrap_ontology("sec").unwrap();
        let ep = db
            .ingest_episode("sec", "turn", ProvenanceTier::UserDirect, "u", "m1", "ep")
            .unwrap();
        let func_pred = db
            .add_ontology_predicate(
                "sec",
                "primary_owner",
                Some(&ty),
                Some(&ty),
                false,
                false,
                true,
                false,
                None,
            )
            .unwrap();
        let cap_pred = db
            .add_ontology_predicate(
                "sec",
                "backup_peer",
                Some(&ty),
                Some(&ty),
                false,
                false,
                false,
                false,
                Some(2),
            )
            .unwrap();
        let canon = db
            .upsert_entity(
                "sec",
                "CanonNode",
                &ty,
                "canonical_only_tok",
                &[],
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let alias = db
            .upsert_entity(
                "sec",
                "AliasNode",
                &ty,
                "alias_only_summary_tok",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let p1 = db
            .upsert_entity(
                "sec",
                "PeerOne",
                &ty,
                "p1",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let p2 = db
            .upsert_entity(
                "sec",
                "PeerTwo",
                &ty,
                "p2",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let p3 = db
            .upsert_entity(
                "sec",
                "PeerThree",
                &ty,
                "p3",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();

        // Direct edges between alias and canon (both directions) must be deleted.
        let r_ac = db
            .upsert_relation(
                "sec",
                &alias.id,
                &pr,
                &canon.id,
                None,
                None,
                8000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "a->c",
            )
            .unwrap();
        let r_ca = db
            .upsert_relation(
                "sec",
                &canon.id,
                &pr,
                &alias.id,
                None,
                None,
                8000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "c->a",
            )
            .unwrap();

        // Colliding (src, predicate, dst) edges: alias has higher confidence, must win.
        let r_dup_canon = db
            .upsert_relation(
                "sec",
                &canon.id,
                &pr,
                &p1.id,
                None,
                None,
                6000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "dup-low",
            )
            .unwrap();
        let r_dup_alias = db
            .upsert_relation(
                "sec",
                &alias.id,
                &pr,
                &p1.id,
                None,
                None,
                9200,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "dup-high",
            )
            .unwrap();

        // Functional predicate conflict: canon has higher confidence, alias edge must be tombstoned.
        let r_func_canon = db
            .upsert_relation(
                "sec",
                &canon.id,
                &func_pred,
                &p1.id,
                None,
                None,
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "func-hi",
            )
            .unwrap();
        let r_func_alias = db
            .upsert_relation(
                "sec",
                &alias.id,
                &func_pred,
                &p2.id,
                None,
                None,
                7000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "func-lo",
            )
            .unwrap();

        // Max cardinality 2: canon has p1 (9500) and p2 (9000), alias adds p3 (6000) -> p3 tombstoned.
        let r_cap1 = db
            .upsert_relation(
                "sec",
                &canon.id,
                &cap_pred,
                &p1.id,
                None,
                None,
                9500,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "cap1",
            )
            .unwrap();
        let r_cap2 = db
            .upsert_relation(
                "sec",
                &canon.id,
                &cap_pred,
                &p2.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "cap2",
            )
            .unwrap();
        let r_cap3_alias = db
            .upsert_relation(
                "sec",
                &alias.id,
                &cap_pred,
                &p3.id,
                None,
                None,
                6000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "cap3",
            )
            .unwrap();

        db.upsert_vector(
            "entity",
            &alias.id,
            "sec",
            "hash-ngram-v1",
            &[0.5, 0.5],
            "ha",
        )
        .unwrap();
        db.upsert_vector(
            "entity",
            &canon.id,
            "sec",
            "hash-ngram-v1",
            &[0.6, 0.8],
            "hc",
        )
        .unwrap();

        assert!(db
            .merge_entity_alias("sec", &alias.id, &canon.id, 0.96)
            .unwrap());

        // Direct edges deleted.
        let direct_cnt: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_relations WHERE id IN (?1, ?2)",
                params![r_ac.id, r_ca.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(direct_cnt, 0);

        // Colliding edges deduped to 1 winner (highest confidence).
        let dup_ids: Vec<String> = {
            let mut stmt = db
                .conn
                .prepare("SELECT id FROM kg_relations WHERE bot_slug = 'sec' AND src_entity_id = ?1 AND predicate_id = ?2 AND dst_entity_id = ?3")
                .unwrap();
            stmt.query_map(params![canon.id, pr, p1.id], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(dup_ids, vec![r_dup_alias.id]);
        let dup_low_exists: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_relations WHERE id = ?1",
                params![r_dup_canon.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dup_low_exists, 0);

        // Functional predicate keeps higher-confidence canon edge, tombstones alias edge.
        let func_canon_tomb: Option<String> = db
            .conn
            .query_row(
                "SELECT tombstoned_at FROM kg_relations WHERE id = ?1",
                params![r_func_canon.id],
                |r| r.get(0),
            )
            .unwrap();
        let func_alias_tomb: Option<String> = db
            .conn
            .query_row(
                "SELECT tombstoned_at FROM kg_relations WHERE id = ?1",
                params![r_func_alias.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(func_canon_tomb.is_none());
        assert!(func_alias_tomb.is_some());

        // max_cardinality=2 keeps p1 & p2 active, tombstones alias edge to p3.
        let active_cap: Vec<String> = {
            let mut stmt = db
                .conn
                .prepare("SELECT id FROM kg_relations WHERE bot_slug = 'sec' AND src_entity_id = ?1 AND predicate_id = ?2 AND tombstoned_at IS NULL AND retracted_at IS NULL")
                .unwrap();
            stmt.query_map(params![canon.id, cap_pred], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(active_cap.len(), 2);
        assert!(active_cap.contains(&r_cap1.id));
        assert!(active_cap.contains(&r_cap2.id));
        let cap3_tomb: Option<String> = db
            .conn
            .query_row(
                "SELECT tombstoned_at FROM kg_relations WHERE id = ?1",
                params![r_cap3_alias.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(cap3_tomb.is_some());

        // FTS5 entry for alias cleaned up; canonical entry & alias name remain searchable.
        let alias_fts_cnt: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_fts WHERE kg_fts MATCH '\"alias_only_summary_tok\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alias_fts_cnt, 0);
        let canon_fts_cnt: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_fts WHERE kg_fts MATCH '\"AliasNode\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(canon_fts_cnt, 1);

        // Vectors for alias removed.
        let alias_vecs: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM kg_vectors WHERE target_id = ?1",
                params![alias.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alias_vecs, 0);
    }

    #[test]
    fn upsert_relation_enforces_max_cardinality_and_bounded_acyclic_bfs() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, ty, _) = db.ensure_bootstrap_ontology("sec").unwrap();
        let ep = db
            .ingest_episode("sec", "turn", ProvenanceTier::UserDirect, "u", "mc", "ep")
            .unwrap();
        let cap_pred = db
            .add_ontology_predicate(
                "sec",
                "assigned_to",
                None,
                None,
                false,
                false,
                false,
                false,
                Some(2),
            )
            .unwrap();
        let src = db
            .upsert_entity(
                "sec",
                "TaskOne",
                &ty,
                "t",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let d1 = db
            .upsert_entity(
                "sec",
                "Dev1",
                &ty,
                "d1",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let d2 = db
            .upsert_entity(
                "sec",
                "Dev2",
                &ty,
                "d2",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let d3 = db
            .upsert_entity(
                "sec",
                "Dev3",
                &ty,
                "d3",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();

        db.upsert_relation(
            "sec",
            &src.id,
            &cap_pred,
            &d1.id,
            Some("2026-01-01T00:00:00Z"),
            Some("2026-06-01T00:00:00Z"),
            9000,
            ProvenanceTier::UserDirect,
            Some(&ep.id),
            "1",
        )
        .unwrap();
        db.upsert_relation(
            "sec",
            &src.id,
            &cap_pred,
            &d2.id,
            Some("2026-01-01T00:00:00Z"),
            Some("2026-06-01T00:00:00Z"),
            9000,
            ProvenanceTier::UserDirect,
            Some(&ep.id),
            "2",
        )
        .unwrap();
        // Overlapping 3rd target fails.
        assert!(matches!(
            db.upsert_relation(
                "sec",
                &src.id,
                &cap_pred,
                &d3.id,
                Some("2026-03-01T00:00:00Z"),
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "3"
            ),
            Err(KgError::PolicyRejected(_))
        ));
        // Non-overlapping window succeeds.
        assert!(db
            .upsert_relation(
                "sec",
                &src.id,
                &cap_pred,
                &d3.id,
                Some("2026-07-01T00:00:00Z"),
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "3-later"
            )
            .is_ok());

        // Bounded acyclic BFS fails closed past 4096 reachable nodes.
        let acyclic_pred = db
            .add_ontology_predicate(
                "sec",
                "depends_on_chain",
                None,
                None,
                false,
                false,
                false,
                true,
                None,
            )
            .unwrap();
        let ts = now_iso();
        db.conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
        for i in 0..=4097usize {
            db.conn
                .execute(
                    "INSERT INTO kg_entities(id, bot_slug, canonical_name, normalized_name, entity_type_id, summary, provenance_tier, created_at, updated_at, last_accessed_at)
                     VALUES (?1, 'sec', ?2, ?2, ?3, 'chain', 'user_direct', ?4, ?4, ?4)",
                    params![format!("chain-{i}"), format!("chain-{i}"), ty, ts],
                )
                .unwrap();
        }
        for i in 0..4097usize {
            db.conn
                .execute(
                    "INSERT INTO kg_relations(id, bot_slug, src_entity_id, predicate_id, dst_entity_id, recorded_at, provenance_tier, confidence, weight)
                     VALUES (?1, 'sec', ?2, ?3, ?4, ?5, 'user_direct', 0.9, 0.9)",
                    params![format!("crel-{i}"), format!("chain-{i}"), acyclic_pred, format!("chain-{}", i + 1), ts],
                )
                .unwrap();
        }
        db.conn.execute_batch("COMMIT;").unwrap();

        let tail = db
            .upsert_entity(
                "sec",
                "ChainHead",
                &ty,
                "head",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        assert!(matches!(
            db.upsert_relation(
                "sec",
                &tail.id,
                &acyclic_pred,
                "chain-0",
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "cap"
            ),
            Err(KgError::CycleDetected(_))
        ));
    }
}
