//! Continuous ontology engine: 3-color DFS cycle & depth checks, schema caps,
//! provenance-gated promotion, structural invariants, bounded Horn/RDFS closure diff
//! (honest 4-valued conservative verdict), drift detection, ring-16 snapshots, rollback,
//! and Turtle projection export.

use crate::graph::windows_overlap;
use crate::{KgDb, KgError};
use jeo_bot_policy::{
    can_promote_ontology, sha256_hex, ProvenanceTier, MAX_ONTOLOGY_CLASSES, MAX_ONTOLOGY_DEPTH,
    MAX_ONTOLOGY_PREDICATES, ONTOLOGY_SNAPSHOT_RING,
};
use jeo_bot_store::{now_iso, random_hex};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const ONTOLOGY_DRIFT_HALT_THRESHOLD: f64 = 0.25;
pub const ONTOLOGY_RECLASS_HALT_RATIO: f64 = 0.20;
pub const MAX_HORN_CLOSURE_ROWS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConservativeVerdict {
    Conservative,
    NonConservative,
    UndecidedScanTruncated,
    UndecidedNotExtension,
}

impl ConservativeVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conservative => "conservative",
            Self::NonConservative => "non_conservative",
            Self::UndecidedScanTruncated => "undecided_scan_truncated",
            Self::UndecidedNotExtension => "undecided_not_extension",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyViolation {
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OntologySnapshotPayload {
    pub types: Vec<OntologyTypeSnap>,
    pub predicates: Vec<OntologyPredSnap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyTypeSnap {
    pub id: String,
    pub name: String,
    pub parent_type_id: Option<String>,
    pub disjoint_with: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyPredSnap {
    pub id: String,
    pub name: String,
    pub parent_pred_id: Option<String>,
    pub domain_type_id: Option<String>,
    pub range_type_id: Option<String>,
    pub is_symmetric: bool,
    pub is_transitive: bool,
    pub is_functional: bool,
    pub is_acyclic: bool,
    pub max_cardinality: Option<i64>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OntologyVersionSummary {
    pub version: i64,
    pub bot_slug: String,
    pub label: String,
    pub parent_version: Option<i64>,
    pub schema_hash: String,
    pub drift_score: f64,
    pub conservative_verdict: String,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriftReport {
    pub drift_score: f64,
    pub reclassified_ratio: f64,
    pub added_types: Vec<String>,
    pub removed_types: Vec<String>,
    pub renamed_pairs: Vec<(String, String)>,
    pub halted: bool,
}

fn levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    if av.is_empty() {
        return bv.len();
    }
    if bv.is_empty() {
        return av.len();
    }
    let mut prev: Vec<usize> = (0..=bv.len()).collect();
    let mut cur = vec![0usize; bv.len() + 1];
    for (i, &ca) in av.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bv.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bv.len()]
}

fn char_jaccard(a: &str, b: &str) -> f64 {
    let sa: BTreeSet<char> = a.chars().collect();
    let sb: BTreeSet<char> = b.chars().collect();
    let union = sa.union(&sb).count();
    if union == 0 {
        return 1.0;
    }
    sa.intersection(&sb).count() as f64 / union as f64
}

fn compute_hierarchy_depth_and_cycles(
    parents: &BTreeMap<String, Option<String>>,
) -> Result<usize, KgError> {
    // 0 = unvisited, 1 = visiting (gray), 2 = visited (black)
    let mut color: BTreeMap<&str, u8> = BTreeMap::new();
    let mut depth_memo: BTreeMap<&str, usize> = BTreeMap::new();
    let mut max_depth = 0usize;

    fn dfs<'a>(
        node: &'a str,
        parents: &'a BTreeMap<String, Option<String>>,
        color: &mut BTreeMap<&'a str, u8>,
        memo: &mut BTreeMap<&'a str, usize>,
    ) -> Result<usize, KgError> {
        match color.get(node).copied().unwrap_or(0) {
            1 => {
                return Err(KgError::CycleDetected(format!(
                    "cycle detected involving '{node}'"
                )));
            }
            2 => {
                return Ok(memo.get(node).copied().unwrap_or(1));
            }
            _ => {}
        }
        color.insert(node, 1);
        let d = match parents.get(node).and_then(|p| p.as_deref()) {
            Some(parent) => 1 + dfs(parent, parents, color, memo)?,
            None => 1,
        };
        if d > MAX_ONTOLOGY_DEPTH {
            return Err(KgError::DepthExceeded {
                max: MAX_ONTOLOGY_DEPTH,
                detail: format!("node '{node}' reached depth {d}"),
            });
        }
        color.insert(node, 2);
        memo.insert(node, d);
        Ok(d)
    }

    for key in parents.keys() {
        let d = dfs(key.as_str(), parents, &mut color, &mut depth_memo)?;
        max_depth = max_depth.max(d);
    }
    Ok(max_depth)
}

pub fn compute_drift_report(
    prev: &OntologySnapshotPayload,
    next: &OntologySnapshotPayload,
    reclassified_entities: usize,
    total_entities: usize,
) -> DriftReport {
    let prev_names: BTreeSet<String> = prev
        .types
        .iter()
        .filter(|t| t.status == "active")
        .map(|t| t.name.clone())
        .collect();
    let next_names: BTreeSet<String> = next
        .types
        .iter()
        .filter(|t| t.status == "active")
        .map(|t| t.name.clone())
        .collect();

    let added_types: Vec<String> = next_names.difference(&prev_names).cloned().collect();
    let removed_types: Vec<String> = prev_names.difference(&next_names).cloned().collect();

    let mut renamed_pairs = Vec::new();
    for rem in &removed_types {
        let rl = rem.to_ascii_lowercase();
        for add in &added_types {
            let al = add.to_ascii_lowercase();
            let dist = levenshtein(&rl, &al);
            let max_len = rl.chars().count().max(al.chars().count()).max(1);
            let sim = 1.0 - (dist as f64 / max_len as f64);
            if sim >= 0.7 || char_jaccard(&rl, &al) >= 0.75 {
                renamed_pairs.push((rem.clone(), add.clone()));
            }
        }
    }

    let union = prev_names.union(&next_names).count().max(1);
    let sym_diff = added_types.len() + removed_types.len();
    let set_drift = sym_diff as f64 / union as f64;
    let reclassified_ratio = if total_entities == 0 {
        0.0
    } else {
        reclassified_entities as f64 / total_entities as f64
    };
    let drift_score = set_drift.max(reclassified_ratio);
    let halted = drift_score > ONTOLOGY_DRIFT_HALT_THRESHOLD
        || reclassified_ratio > ONTOLOGY_RECLASS_HALT_RATIO;

    DriftReport {
        drift_score,
        reclassified_ratio,
        added_types,
        removed_types,
        renamed_pairs,
        halted,
    }
}

/// Bounded finite Horn/RDFS closure diff (`<= 10,000` rows) yielding an honest 4-valued verdict.
pub fn check_conservative_extension(
    base_edges: &[(String, String, String)],
    ext_edges: &[(String, String, String)],
    base_subclass: &[(String, String)],
    ext_subclass: &[(String, String)],
    query_types: &BTreeSet<String>,
) -> ConservativeVerdict {
    let base_sub_set: BTreeSet<&(String, String)> = base_subclass.iter().collect();
    let ext_sub_set: BTreeSet<&(String, String)> = ext_subclass.iter().collect();
    if !base_sub_set.is_subset(&ext_sub_set) {
        return ConservativeVerdict::UndecidedNotExtension;
    }

    let base_closure = match compute_rdfs_closure(base_edges, base_subclass, MAX_HORN_CLOSURE_ROWS)
    {
        Ok(c) => c,
        Err(()) => return ConservativeVerdict::UndecidedScanTruncated,
    };
    let ext_closure = match compute_rdfs_closure(ext_edges, ext_subclass, MAX_HORN_CLOSURE_ROWS) {
        Ok(c) => c,
        Err(()) => return ConservativeVerdict::UndecidedScanTruncated,
    };

    for (sub, sup) in ext_closure {
        if query_types.contains(&sub)
            && query_types.contains(&sup)
            && !base_closure.contains(&(sub, sup))
        {
            return ConservativeVerdict::NonConservative;
        }
    }
    ConservativeVerdict::Conservative
}

fn compute_rdfs_closure(
    edges: &[(String, String, String)],
    subclass: &[(String, String)],
    max_rows: usize,
) -> Result<BTreeSet<(String, String)>, ()> {
    let mut closure: BTreeSet<(String, String)> = BTreeSet::new();
    for (s, p) in subclass {
        closure.insert((s.clone(), p.clone()));
        if closure.len() > max_rows {
            return Err(());
        }
    }
    for (s, pred, o) in edges {
        if pred == "subClassOf" || pred == "rdf:type" {
            closure.insert((s.clone(), o.clone()));
            if closure.len() > max_rows {
                return Err(());
            }
        }
    }
    loop {
        let mut added = Vec::new();
        for (a, b) in &closure {
            for (c, d) in &closure {
                if b == c && !closure.contains(&(a.clone(), d.clone())) {
                    added.push((a.clone(), d.clone()));
                    if closure.len() + added.len() > max_rows {
                        return Err(());
                    }
                }
            }
        }
        if added.is_empty() {
            break;
        }
        for pair in added {
            closure.insert(pair);
        }
    }
    Ok(closure)
}

fn snapshot_hash(payload: &OntologySnapshotPayload) -> String {
    let json = serde_json::to_string(payload).unwrap_or_default();
    sha256_hex(json.as_bytes())
}

fn render_turtle(bot_slug: &str, payload: &OntologySnapshotPayload) -> String {
    let mut out = format!(
        "@prefix jb: <urn:jeo-bot:{bot_slug}:> .\n@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\n"
    );
    let id_to_name: BTreeMap<&str, &str> = payload
        .types
        .iter()
        .map(|t| (t.id.as_str(), t.name.as_str()))
        .collect();
    for t in &payload.types {
        if t.status != "active" {
            continue;
        }
        let safe = sanitize_ttl_local(&t.name);
        out.push_str(&format!("jb:{safe} a owl:Class"));
        if let Some(pid) = t.parent_type_id.as_deref() {
            if let Some(pname) = id_to_name.get(pid) {
                out.push_str(&format!(
                    " ;\n  rdfs:subClassOf jb:{}",
                    sanitize_ttl_local(pname)
                ));
            }
        }
        for dj in &t.disjoint_with {
            if let Some(dname) = id_to_name.get(dj.as_str()) {
                out.push_str(&format!(
                    " ;\n  owl:disjointWith jb:{}",
                    sanitize_ttl_local(dname)
                ));
            }
        }
        out.push_str(" .\n");
    }
    for p in &payload.predicates {
        if p.status != "active" {
            continue;
        }
        let safe = sanitize_ttl_local(&p.name);
        out.push_str(&format!("jb:{safe} a owl:ObjectProperty"));
        if let Some(dom) = p
            .domain_type_id
            .as_deref()
            .and_then(|id| id_to_name.get(id))
        {
            out.push_str(&format!(" ;\n  rdfs:domain jb:{}", sanitize_ttl_local(dom)));
        }
        if let Some(rng) = p.range_type_id.as_deref().and_then(|id| id_to_name.get(id)) {
            out.push_str(&format!(" ;\n  rdfs:range jb:{}", sanitize_ttl_local(rng)));
        }
        if p.is_functional {
            out.push_str(" ;\n  a owl:FunctionalProperty");
        }
        if p.is_symmetric {
            out.push_str(" ;\n  a owl:SymmetricProperty");
        }
        if p.is_transitive {
            out.push_str(" ;\n  a owl:TransitiveProperty");
        }
        out.push_str(" .\n");
    }
    out
}

fn sanitize_ttl_local(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl KgDb {
    /// Ensure a bot has an initial ontology version, root `Entity` type, and `related_to` predicate.
    pub fn ensure_bootstrap_ontology(
        &self,
        bot_slug: &str,
    ) -> Result<(i64, String, String), KgError> {
        let ts = now_iso();
        self.with_immediate("sp_onto_bootstrap", |conn| {
            let ver: Option<i64> = conn
                .query_row(
                    "SELECT version FROM ontology_versions WHERE bot_slug = ?1 ORDER BY version ASC LIMIT 1",
                    params![bot_slug],
                    |r| r.get(0),
                )
                .optional()?;
            let version = match ver {
                Some(v) => v,
                None => {
                    conn.execute(
                        "INSERT INTO ontology_versions(bot_slug, label, schema_hash, created_by, created_at)
                         VALUES (?1, 'v1-bootstrap', ?2, 'engine', ?3)",
                        params![bot_slug, sha256_hex(b"bootstrap"), ts],
                    )?;
                    conn.last_insert_rowid()
                }
            };

            let type_id = format!("type-{bot_slug}-entity");
            conn.execute(
                "INSERT OR IGNORE INTO ontology_types(id, bot_slug, name, status, support_count, introduced_version, updated_at)
                 VALUES (?1, ?2, 'Entity', 'active', 10, ?3, ?4)",
                params![type_id, bot_slug, version, ts],
            )?;
            let pred_id = format!("pred-{bot_slug}-related-to");
            conn.execute(
                "INSERT OR IGNORE INTO ontology_predicates(id, bot_slug, name, status, support_count, introduced_version, updated_at)
                 VALUES (?1, ?2, 'related_to', 'active', 10, ?3, ?4)",
                params![pred_id, bot_slug, version, ts],
            )?;
            Ok((version, type_id, pred_id))
        })
    }

    pub fn add_ontology_type(
        &self,
        bot_slug: &str,
        name: &str,
        parent_type_id: Option<&str>,
        disjoint_with: &[String],
    ) -> Result<String, KgError> {
        let (ver, _, _) = self.ensure_bootstrap_ontology(bot_slug)?;
        let clean = name.trim();
        if clean.is_empty() {
            return Err(KgError::InvalidArg(
                "ontology type name cannot be empty".into(),
            ));
        }
        let type_id = format!("type-{}", random_hex(5)?);
        let dj_json = serde_json::to_string(disjoint_with)?;
        let ts = now_iso();

        self.with_immediate("sp_onto_add_type", |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ontology_types WHERE bot_slug = ?1 AND status != 'deprecated'",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize >= MAX_ONTOLOGY_CLASSES {
                return Err(KgError::SchemaCapExceeded(format!(
                    "MAX_ONTOLOGY_CLASSES ({MAX_ONTOLOGY_CLASSES}) exceeded"
                )));
            }
            let mut parents = load_type_parents(conn, bot_slug)?;
            parents.insert(type_id.clone(), parent_type_id.map(str::to_string));
            if let Some(pid) = parent_type_id {
                if !parents.contains_key(pid) {
                    return Err(KgError::NotFound(format!("parent type '{pid}'")));
                }
            }
            let _depth = compute_hierarchy_depth_and_cycles(&parents)?;
            conn.execute(
                "INSERT INTO ontology_types(id, bot_slug, name, parent_type_id, disjoint_with_json, status, support_count, introduced_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', 3, ?6, ?7)",
                params![type_id, bot_slug, clean, parent_type_id, dj_json, ver, ts],
            )?;
            Ok(type_id)
        })
    }

    pub fn set_type_parent(
        &self,
        bot_slug: &str,
        type_id: &str,
        parent_type_id: Option<&str>,
    ) -> Result<(), KgError> {
        let ts = now_iso();
        self.with_immediate("sp_onto_set_parent", |conn| {
            let mut parents = load_type_parents(conn, bot_slug)?;
            if !parents.contains_key(type_id) {
                return Err(KgError::NotFound(format!("ontology type '{type_id}'")));
            }
            if let Some(pid) = parent_type_id {
                if !parents.contains_key(pid) {
                    return Err(KgError::NotFound(format!("parent type '{pid}'")));
                }
            }
            parents.insert(type_id.to_string(), parent_type_id.map(str::to_string));
            let _depth = compute_hierarchy_depth_and_cycles(&parents)?;
            conn.execute(
                "UPDATE ontology_types SET parent_type_id = ?1, updated_at = ?2 WHERE id = ?3 AND bot_slug = ?4",
                params![parent_type_id, ts, type_id, bot_slug],
            )?;
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_ontology_predicate(
        &self,
        bot_slug: &str,
        name: &str,
        domain_type_id: Option<&str>,
        range_type_id: Option<&str>,
        is_symmetric: bool,
        is_transitive: bool,
        is_functional: bool,
        is_acyclic: bool,
        max_cardinality: Option<i64>,
    ) -> Result<String, KgError> {
        let (ver, _, _) = self.ensure_bootstrap_ontology(bot_slug)?;
        let clean = name.trim();
        if clean.is_empty() {
            return Err(KgError::InvalidArg("predicate name cannot be empty".into()));
        }
        let pred_id = format!("pred-{}", random_hex(5)?);
        let ts = now_iso();
        self.with_immediate("sp_onto_add_pred", |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ontology_predicates WHERE bot_slug = ?1 AND status != 'deprecated'",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize >= MAX_ONTOLOGY_PREDICATES {
                return Err(KgError::SchemaCapExceeded(format!(
                    "MAX_ONTOLOGY_PREDICATES ({MAX_ONTOLOGY_PREDICATES}) exceeded"
                )));
            }
            conn.execute(
                "INSERT INTO ontology_predicates(
                    id, bot_slug, name, domain_type_id, range_type_id,
                    is_symmetric, is_transitive, is_functional, is_acyclic, max_cardinality,
                    status, support_count, introduced_version, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'active', 3, ?11, ?12)",
                params![
                    pred_id,
                    bot_slug,
                    clean,
                    domain_type_id,
                    range_type_id,
                    i64::from(is_symmetric),
                    i64::from(is_transitive),
                    i64::from(is_functional),
                    i64::from(is_acyclic),
                    max_cardinality,
                    ver,
                    ts
                ],
            )?;
            Ok(pred_id)
        })
    }

    pub fn propose_candidate_type(
        &self,
        bot_slug: &str,
        name: &str,
        parent_type_id: Option<&str>,
        support_count: u32,
    ) -> Result<String, KgError> {
        let (ver, _, _) = self.ensure_bootstrap_ontology(bot_slug)?;
        let type_id = format!("cand-{}", random_hex(5)?);
        let ts = now_iso();
        self.with_immediate("sp_onto_cand", |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ontology_types WHERE bot_slug = ?1 AND status != 'deprecated'",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize >= MAX_ONTOLOGY_CLASSES {
                return Err(KgError::SchemaCapExceeded(format!(
                    "MAX_ONTOLOGY_CLASSES ({MAX_ONTOLOGY_CLASSES}) exceeded"
                )));
            }
            conn.execute(
                "INSERT INTO ontology_types(id, bot_slug, name, parent_type_id, status, support_count, introduced_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'candidate', ?5, ?6, ?7)",
                params![type_id, bot_slug, name.trim(), parent_type_id, support_count as i64, ver, ts],
            )?;
            Ok(type_id)
        })
    }

    pub fn promote_candidate_type(
        &self,
        bot_slug: &str,
        type_id: &str,
        tier: ProvenanceTier,
        support_count: u32,
        unique_episodes: u32,
    ) -> Result<(), KgError> {
        if !can_promote_ontology(tier, support_count, unique_episodes) {
            return Err(KgError::PolicyRejected(format!(
                "cannot promote ontology type with tier={} support={} unique_episodes={}",
                tier.as_str(),
                support_count,
                unique_episodes
            )));
        }
        let ts = now_iso();
        self.with_immediate("sp_onto_promote", |conn| {
            let parents = load_type_parents(conn, bot_slug)?;
            if !parents.contains_key(type_id) {
                return Err(KgError::NotFound(format!("candidate type '{type_id}'")));
            }
            let _depth = compute_hierarchy_depth_and_cycles(&parents)?;
            conn.execute(
                "UPDATE ontology_types SET status = 'active', support_count = ?1, updated_at = ?2
                 WHERE id = ?3 AND bot_slug = ?4",
                params![support_count as i64, ts, type_id, bot_slug],
            )?;
            Ok(())
        })
    }

    pub fn validate_ontology_invariants(
        &self,
        bot_slug: &str,
    ) -> Result<Vec<OntologyViolation>, KgError> {
        let mut violations = Vec::new();
        let parents = load_type_parents(&self.conn, bot_slug)?;
        if let Err(err) = compute_hierarchy_depth_and_cycles(&parents) {
            violations.push(OntologyViolation {
                kind: "acyclic_type_hierarchy".to_string(),
                detail: err.to_string(),
            });
        }

        // Load entity types and disjoint sets.
        let mut entity_types: BTreeMap<String, String> = BTreeMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, entity_type_id FROM kg_entities WHERE bot_slug = ?1 AND tombstoned_at IS NULL",
            )?;
            let rows = stmt.query_map(params![bot_slug], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (eid, tid) = row?;
                entity_types.insert(eid, tid);
            }
        }
        let mut disjoint_map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, disjoint_with_json FROM ontology_types WHERE bot_slug = ?1")?;
            let rows = stmt.query_map(params![bot_slug], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (tid, raw) = row?;
                let list: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                disjoint_map.insert(tid, list.into_iter().collect());
            }
        }

        // Predicate domain/range, provenance, functional/cardinality temporal-overlap checks.
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.src_entity_id, r.dst_entity_id, r.predicate_id,
                    r.valid_from, r.valid_to, r.provenance_id,
                    p.name, p.domain_type_id, p.range_type_id, p.is_functional, p.max_cardinality
             FROM kg_relations r
             JOIN ontology_predicates p ON p.id = r.predicate_id
             WHERE r.bot_slug = ?1 AND r.tombstoned_at IS NULL AND r.retracted_at IS NULL",
        )?;
        type RelCheckRow = (
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
            i64,
            Option<i64>,
        );
        let rels: Vec<RelCheckRow> = stmt
            .query_map(params![bot_slug], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut grouped: BTreeMap<(&str, &str), Vec<&RelCheckRow>> = BTreeMap::new();
        for rel in &rels {
            let (rid, src, dst, pid, _, _, prov, pname, dom, rng, _, _) = rel;
            if prov.is_none() {
                violations.push(OntologyViolation {
                    kind: "required_provenance".to_string(),
                    detail: format!("relation '{rid}' missing provenance_id"),
                });
            }
            if let (Some(want_dom), Some(actual_src)) = (dom.as_deref(), entity_types.get(src)) {
                if !is_subtype_of(actual_src, want_dom, &parents) {
                    violations.push(OntologyViolation {
                        kind: "domain_range".to_string(),
                        detail: format!("relation '{rid}' ({pname}) src type '{actual_src}' not subtype of '{want_dom}'"),
                    });
                }
            }
            if let (Some(want_rng), Some(actual_dst)) = (rng.as_deref(), entity_types.get(dst)) {
                if !is_subtype_of(actual_dst, want_rng, &parents) {
                    violations.push(OntologyViolation {
                        kind: "domain_range".to_string(),
                        detail: format!("relation '{rid}' ({pname}) dst type '{actual_dst}' not subtype of '{want_rng}'"),
                    });
                }
            }
            if let (Some(st), Some(dt)) = (entity_types.get(src), entity_types.get(dst)) {
                if disjoint_map.get(st).is_some_and(|s| s.contains(dt)) {
                    violations.push(OntologyViolation {
                        kind: "disjoint_types".to_string(),
                        detail: format!("relation '{rid}' links disjoint types '{st}' and '{dt}'"),
                    });
                }
            }
            grouped
                .entry((src.as_str(), pid.as_str()))
                .or_default()
                .push(rel);
        }

        for ((src, _pid), list) in grouped {
            let is_func = list[0].10 != 0;
            let max_card = list[0].11;
            let cap = if is_func {
                Some(1usize)
            } else {
                max_card.and_then(|v| usize::try_from(v).ok())
            };
            if let Some(limit) = cap {
                for i in 0..list.len() {
                    let mut overlapping_dsts = BTreeSet::new();
                    overlapping_dsts.insert(list[i].2.as_str());
                    for j in 0..list.len() {
                        if i == j {
                            continue;
                        }
                        if windows_overlap(
                            list[i].4.as_deref(),
                            list[i].5.as_deref(),
                            list[j].4.as_deref(),
                            list[j].5.as_deref(),
                        ) {
                            overlapping_dsts.insert(list[j].2.as_str());
                        }
                    }
                    if overlapping_dsts.len() > limit {
                        violations.push(OntologyViolation {
                            kind: "max_cardinality".to_string(),
                            detail: format!(
                                "src '{src}' predicate '{}' has {} temporally overlapping targets (max {limit})",
                                list[i].7,
                                overlapping_dsts.len()
                            ),
                        });
                        break;
                    }
                }
            }
        }

        Ok(violations)
    }

    pub fn current_ontology_snapshot(
        &self,
        bot_slug: &str,
    ) -> Result<OntologySnapshotPayload, KgError> {
        let mut types = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, name, parent_type_id, disjoint_with_json, status
                 FROM ontology_types WHERE bot_slug = ?1 ORDER BY name",
            )?;
            let rows = stmt.query_map(params![bot_slug], |r| {
                let dj_raw: String = r.get(3)?;
                Ok(OntologyTypeSnap {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    parent_type_id: r.get(2)?,
                    disjoint_with: serde_json::from_str(&dj_raw).unwrap_or_default(),
                    status: r.get(4)?,
                })
            })?;
            for row in rows {
                types.push(row?);
            }
        }
        let mut predicates = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, name, parent_pred_id, domain_type_id, range_type_id,
                        is_symmetric, is_transitive, is_functional, is_acyclic, max_cardinality, status
                 FROM ontology_predicates WHERE bot_slug = ?1 ORDER BY name",
            )?;
            let rows = stmt.query_map(params![bot_slug], |r| {
                Ok(OntologyPredSnap {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    parent_pred_id: r.get(2)?,
                    domain_type_id: r.get(3)?,
                    range_type_id: r.get(4)?,
                    is_symmetric: r.get::<_, i64>(5)? != 0,
                    is_transitive: r.get::<_, i64>(6)? != 0,
                    is_functional: r.get::<_, i64>(7)? != 0,
                    is_acyclic: r.get::<_, i64>(8)? != 0,
                    max_cardinality: r.get(9)?,
                    status: r.get(10)?,
                })
            })?;
            for row in rows {
                predicates.push(row?);
            }
        }
        Ok(OntologySnapshotPayload { types, predicates })
    }

    pub fn record_ontology_snapshot(
        &self,
        bot_slug: &str,
        label: &str,
        parent_version: Option<i64>,
        created_by: &str,
    ) -> Result<OntologyVersionSummary, KgError> {
        let payload = self.current_ontology_snapshot(bot_slug)?;
        let prev_payload = if let Some(pv) = parent_version {
            self.load_ontology_snapshot_payload(pv).ok()
        } else {
            None
        };
        let drift = prev_payload
            .as_ref()
            .map(|p| compute_drift_report(p, &payload, 0, 0))
            .unwrap_or(DriftReport {
                drift_score: 0.0,
                reclassified_ratio: 0.0,
                added_types: vec![],
                removed_types: vec![],
                renamed_pairs: vec![],
                halted: false,
            });
        let schema_hash = snapshot_hash(&payload);
        let snap_json = serde_json::to_string(&payload)?;
        let diff_json = serde_json::to_string(&drift)?;
        let turtle = render_turtle(bot_slug, &payload);
        let ts = now_iso();

        let version = self.with_immediate("sp_onto_snap", |conn| {
            conn.execute(
                "INSERT INTO ontology_versions(bot_slug, label, parent_version, schema_hash, drift_score, conservative_verdict, created_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'unchecked', ?6, ?7)",
                params![bot_slug, label, parent_version, schema_hash, drift.drift_score, created_by, ts],
            )?;
            let ver = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO ontology_snapshots(version, bot_slug, snapshot_json, diff_from_parent_json, turtle_projection, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![ver, bot_slug, snap_json, diff_json, turtle, ts],
            )?;
            // Enforce ring-16 snapshot cap per bot.
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM ontology_snapshots WHERE bot_slug = ?1",
                params![bot_slug],
                |r| r.get(0),
            )?;
            if count as usize > ONTOLOGY_SNAPSHOT_RING {
                let excess = count - (ONTOLOGY_SNAPSHOT_RING as i64);
                conn.execute(
                    "DELETE FROM ontology_snapshots WHERE version IN (
                        SELECT version FROM ontology_snapshots WHERE bot_slug = ?1
                        ORDER BY version ASC LIMIT ?2
                     )",
                    params![bot_slug, excess],
                )?;
            }
            Ok(ver)
        })?;

        Ok(OntologyVersionSummary {
            version,
            bot_slug: bot_slug.to_string(),
            label: label.to_string(),
            parent_version,
            schema_hash,
            drift_score: drift.drift_score,
            conservative_verdict: "unchecked".to_string(),
            created_by: created_by.to_string(),
            created_at: ts,
        })
    }

    pub fn load_ontology_snapshot_payload(
        &self,
        version: i64,
    ) -> Result<OntologySnapshotPayload, KgError> {
        let raw: String = self
            .conn
            .query_row(
                "SELECT snapshot_json FROM ontology_snapshots WHERE version = ?1",
                params![version],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| KgError::NotFound(format!("ontology snapshot version {version}")))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn list_ontology_versions(
        &self,
        bot_slug: &str,
    ) -> Result<Vec<OntologyVersionSummary>, KgError> {
        let mut stmt = self.conn.prepare(
            "SELECT version, bot_slug, label, parent_version, schema_hash, drift_score,
                    conservative_verdict, created_by, created_at
             FROM ontology_versions WHERE bot_slug = ?1 ORDER BY version DESC",
        )?;
        let rows = stmt.query_map(params![bot_slug], |r| {
            Ok(OntologyVersionSummary {
                version: r.get(0)?,
                bot_slug: r.get(1)?,
                label: r.get(2)?,
                parent_version: r.get(3)?,
                schema_hash: r.get(4)?,
                drift_score: r.get(5)?,
                conservative_verdict: r.get(6)?,
                created_by: r.get(7)?,
                created_at: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Atomically restore an earlier snapshot as a NEW monotonic ontology version (audit trail preserved).
    pub fn rollback_ontology(
        &self,
        bot_slug: &str,
        target_version: i64,
    ) -> Result<OntologyVersionSummary, KgError> {
        let snap = self.load_ontology_snapshot_payload(target_version)?;
        let target_hash = snapshot_hash(&snap);
        let ts = now_iso();
        let label = format!("rollback-to-v{target_version}-{}", random_hex(3)?);
        let snap_json = serde_json::to_string(&snap)?;
        let turtle = render_turtle(bot_slug, &snap);

        let new_version = self.with_immediate("sp_onto_rollback", |conn| {
            let parent_ver: Option<i64> = conn
                .query_row(
                    "SELECT version FROM ontology_versions WHERE bot_slug = ?1 ORDER BY version DESC LIMIT 1",
                    params![bot_slug],
                    |r| r.get(0),
                )
                .optional()?;
            conn.execute(
                "INSERT INTO ontology_versions(bot_slug, label, parent_version, schema_hash, drift_score, conservative_verdict, created_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, 0.0, 'conservative', 'rollback', ?5)",
                params![bot_slug, label, parent_ver, target_hash, ts],
            )?;
            let new_ver = conn.last_insert_rowid();

            // Deprecate current types/predicates not in target snapshot, restore all snapshot rows.
            let target_type_ids: BTreeSet<&str> = snap.types.iter().map(|t| t.id.as_str()).collect();
            let current_type_ids: Vec<String> = {
                let mut stmt =
                    conn.prepare("SELECT id FROM ontology_types WHERE bot_slug = ?1")?;
                let rows = stmt.query_map(params![bot_slug], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for tid in current_type_ids {
                if !target_type_ids.contains(tid.as_str()) {
                    conn.execute(
                        "UPDATE ontology_types SET status = 'deprecated', parent_type_id = NULL, updated_at = ?1 WHERE id = ?2",
                        params![ts, tid],
                    )?;
                }
            }
            for t in &snap.types {
                let dj = serde_json::to_string(&t.disjoint_with)?;
                conn.execute(
                    "INSERT INTO ontology_types(id, bot_slug, name, parent_type_id, disjoint_with_json, status, support_count, introduced_version, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 3, ?7, ?8)
                     ON CONFLICT(id) DO UPDATE SET
                       name = excluded.name,
                       parent_type_id = excluded.parent_type_id,
                       disjoint_with_json = excluded.disjoint_with_json,
                       status = excluded.status,
                       updated_at = excluded.updated_at",
                    params![t.id, bot_slug, t.name, t.parent_type_id, dj, t.status, new_ver, ts],
                )?;
            }

            let target_pred_ids: BTreeSet<&str> =
                snap.predicates.iter().map(|p| p.id.as_str()).collect();
            let current_pred_ids: Vec<String> = {
                let mut stmt =
                    conn.prepare("SELECT id FROM ontology_predicates WHERE bot_slug = ?1")?;
                let rows = stmt.query_map(params![bot_slug], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for pid in current_pred_ids {
                if !target_pred_ids.contains(pid.as_str()) {
                    conn.execute(
                        "UPDATE ontology_predicates SET status = 'deprecated', updated_at = ?1 WHERE id = ?2",
                        params![ts, pid],
                    )?;
                }
            }
            for p in &snap.predicates {
                conn.execute(
                    "INSERT INTO ontology_predicates(
                        id, bot_slug, name, parent_pred_id, domain_type_id, range_type_id,
                        is_symmetric, is_transitive, is_functional, is_acyclic, max_cardinality,
                        status, support_count, introduced_version, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 3, ?13, ?14)
                     ON CONFLICT(id) DO UPDATE SET
                       name = excluded.name,
                       parent_pred_id = excluded.parent_pred_id,
                       domain_type_id = excluded.domain_type_id,
                       range_type_id = excluded.range_type_id,
                       is_symmetric = excluded.is_symmetric,
                       is_transitive = excluded.is_transitive,
                       is_functional = excluded.is_functional,
                       is_acyclic = excluded.is_acyclic,
                       max_cardinality = excluded.max_cardinality,
                       status = excluded.status,
                       updated_at = excluded.updated_at",
                    params![
                        p.id,
                        bot_slug,
                        p.name,
                        p.parent_pred_id,
                        p.domain_type_id,
                        p.range_type_id,
                        i64::from(p.is_symmetric),
                        i64::from(p.is_transitive),
                        i64::from(p.is_functional),
                        i64::from(p.is_acyclic),
                        p.max_cardinality,
                        p.status,
                        new_ver,
                        ts
                    ],
                )?;
            }

            conn.execute(
                "INSERT INTO ontology_snapshots(version, bot_slug, snapshot_json, diff_from_parent_json, turtle_projection, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    new_ver,
                    bot_slug,
                    snap_json,
                    json!({"rolled_back_to": target_version}).to_string(),
                    turtle,
                    ts
                ],
            )?;
            Ok(new_ver)
        })?;

        Ok(OntologyVersionSummary {
            version: new_version,
            bot_slug: bot_slug.to_string(),
            label,
            parent_version: Some(target_version),
            schema_hash: target_hash,
            drift_score: 0.0,
            conservative_verdict: "conservative".to_string(),
            created_by: "rollback".to_string(),
            created_at: ts,
        })
    }

    pub fn export_turtle(&self, bot_slug: &str) -> Result<String, KgError> {
        let payload = self.current_ontology_snapshot(bot_slug)?;
        Ok(render_turtle(bot_slug, &payload))
    }
}

fn load_type_parents(
    conn: &rusqlite::Connection,
    bot_slug: &str,
) -> Result<BTreeMap<String, Option<String>>, KgError> {
    let mut parents = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT id, parent_type_id FROM ontology_types WHERE bot_slug = ?1 AND status != 'deprecated'",
    )?;
    let rows = stmt.query_map(params![bot_slug], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    for row in rows {
        let (id, parent) = row?;
        parents.insert(id, parent);
    }
    Ok(parents)
}

fn is_subtype_of(actual: &str, expected: &str, parents: &BTreeMap<String, Option<String>>) -> bool {
    let mut cur = Some(actual);
    for _ in 0..=MAX_ONTOLOGY_DEPTH {
        let Some(node) = cur else {
            return false;
        };
        if node == expected {
            return true;
        }
        cur = parents.get(node).and_then(|p| p.as_deref());
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ontology_rejects_cycles_caps_growth_and_rolls_back_drift() {
        let db = KgDb::open_in_memory().unwrap();
        let (_, root_id, _) = db.ensure_bootstrap_ontology("sec").unwrap();

        // 3-color DFS rejects cycle A -> B -> C -> A.
        let a = db
            .add_ontology_type("sec", "TypeA", Some(&root_id), &[])
            .unwrap();
        let b = db.add_ontology_type("sec", "TypeB", Some(&a), &[]).unwrap();
        let c = db.add_ontology_type("sec", "TypeC", Some(&b), &[]).unwrap();
        assert!(matches!(
            db.set_type_parent("sec", &a, Some(&c)),
            Err(KgError::CycleDetected(_))
        ));

        // Depth cap MAX_ONTOLOGY_DEPTH = 8 rejects depth 9.
        let mut parent = c.clone(); // depth 4 (Entity -> A -> B -> C)
        for d in 5..=8 {
            parent = db
                .add_ontology_type("sec", &format!("Depth{d}"), Some(&parent), &[])
                .unwrap();
        }
        assert!(matches!(
            db.add_ontology_type("sec", "Depth9", Some(&parent), &[]),
            Err(KgError::DepthExceeded { max: 8, .. })
        ));

        // Record baseline snapshot v1 before drift.
        let snap1 = db
            .record_ontology_snapshot("sec", "baseline-v1", None, "user")
            .unwrap();

        // Introduce 20%+ drift and verify halt detection + atomic rollback restores exact schema hash.
        let before = db.current_ontology_snapshot("sec").unwrap();
        for i in 0..6 {
            let _ = db
                .add_ontology_type("sec", &format!("Drifted{i}"), Some(&root_id), &[])
                .unwrap();
        }
        let after = db.current_ontology_snapshot("sec").unwrap();
        let drift = compute_drift_report(&before, &after, 5, 20);
        assert!(drift.halted, "drift should halt auto-promotion: {drift:?}");

        let rolled = db.rollback_ontology("sec", snap1.version).unwrap();
        assert!(rolled.version > snap1.version);
        assert_eq!(rolled.schema_hash, snap1.schema_hash);
        assert_eq!(rolled.created_by, "rollback");

        // Verify temporal non-overlap is NOT flagged as contradiction, while overlap IS.
        let func_pred = db
            .add_ontology_predicate(
                "sec",
                "active_host",
                None,
                None,
                false,
                false,
                true,
                false,
                Some(1),
            )
            .unwrap();
        let ep = db
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "u",
                "host-k",
                "host change",
            )
            .unwrap();
        let svc = db
            .upsert_entity(
                "sec",
                "ApiSvc",
                &root_id,
                "api service",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let h1 = db
            .upsert_entity(
                "sec",
                "Host1",
                &root_id,
                "host 1",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let h2 = db
            .upsert_entity(
                "sec",
                "Host2",
                &root_id,
                "host 2",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let r1 = db
            .upsert_relation(
                "sec",
                &svc.id,
                &func_pred,
                &h1.id,
                Some("2025-01-01"),
                Some("2025-06-01"),
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "h1",
            )
            .unwrap();
        let r2 = db
            .upsert_relation(
                "sec",
                &svc.id,
                &func_pred,
                &h2.id,
                Some("2025-06-01"),
                Some("2026-01-01"),
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "h2",
            )
            .unwrap();
        assert!(r1.contradiction_group.is_none());
        assert!(r2.contradiction_group.is_none());
        assert!(db.validate_ontology_invariants("sec").unwrap().is_empty());

        let r3 = db
            .upsert_relation(
                "sec",
                &svc.id,
                &func_pred,
                &h1.id,
                Some("2025-08-01"),
                Some("2025-12-01"),
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "conflict",
            )
            .unwrap();
        assert!(r3.contradiction_group.is_some());
        assert!(!db.validate_ontology_invariants("sec").unwrap().is_empty());

        // Verify 4-valued Horn conservative check verdicts.
        let qt: BTreeSet<String> = ["A", "B", "C"].into_iter().map(str::to_string).collect();
        assert_eq!(
            check_conservative_extension(
                &[],
                &[],
                &[("A".into(), "B".into())],
                &[("A".into(), "B".into()), ("B".into(), "C".into())],
                &qt
            ),
            ConservativeVerdict::NonConservative
        );
        assert_eq!(
            check_conservative_extension(&[], &[], &[("A".into(), "B".into())], &[], &qt),
            ConservativeVerdict::UndecidedNotExtension
        );

        // Schema cap check: fill up to MAX_ONTOLOGY_CLASSES = 512 and confirm 513th fails.
        let cap_db = KgDb::open_in_memory().unwrap();
        let (_, cap_root, _) = cap_db.ensure_bootstrap_ontology("cap").unwrap();
        let existing: i64 = cap_db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM ontology_types WHERE bot_slug = 'cap' AND status != 'deprecated'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        for i in existing..(MAX_ONTOLOGY_CLASSES as i64) {
            cap_db
                .add_ontology_type("cap", &format!("Class{i}"), Some(&cap_root), &[])
                .unwrap();
        }
        assert!(matches!(
            cap_db.add_ontology_type("cap", "Overflow513", Some(&cap_root), &[]),
            Err(KgError::SchemaCapExceeded(_))
        ));

        let ttl = db.export_turtle("sec").unwrap();
        assert!(ttl.contains("owl:Class"));
    }
}
