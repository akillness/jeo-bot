//! Non-destructive 3-registry bridge projecting:
//! 1. `kg.db` `skill_registry` (passed via `KgSkillSnapshot`)
//! 2. `state.db` v13 `bot_skills_v2`
//! 3. `state.db` v14 `plugins_v2`
//! 4. `state.db` v16 `verified_skill_contracts`
//!
//! Projects them into a single canonical SHA-256 + FSM status projection.

use crate::PluginError;
use jeo_bot_store::{StateDb, VerifiedSkillContractRecord};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KgSkillSnapshot {
    pub bot_slug: String,
    pub name: String,
    pub state: String,
    pub content_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnifiedSkillEntry {
    pub key: String,
    pub slug: String,
    pub owner_bot_slug: Option<String>,
    pub kg_state: Option<String>,
    pub kg_sha256: Option<String>,
    pub bot_skill_v2_enabled: Option<bool>,
    pub bot_skill_v2_sha256: Option<String>,
    pub plugin_v2_state: Option<String>,
    pub plugin_v2_sha256: Option<String>,
    pub contract_id: Option<String>,
    pub contract_scope: Option<String>,
    pub contract_state: Option<String>,
    pub contract_sha256: Option<String>,
    pub sha_consistent: bool,
    pub drift_notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnifiedRegistryProjection {
    pub total_entries: usize,
    pub consistent_entries: usize,
    pub drift_count: usize,
    pub entries: Vec<UnifiedSkillEntry>,
}

/// Non-destructively bridge `kg.db` `skill_registry`, `state.db` v13 `bot_skills_v2`,
/// `state.db` v14 `plugins_v2`, and `state.db` v16 `verified_skill_contracts`.
fn ensure_entry<'a>(
    map: &'a mut BTreeMap<String, UnifiedSkillEntry>,
    scope_key: String,
    slug: &str,
    owner: Option<String>,
) -> &'a mut UnifiedSkillEntry {
    map.entry(scope_key.clone())
        .or_insert_with(|| UnifiedSkillEntry {
            key: scope_key,
            slug: slug.to_string(),
            owner_bot_slug: owner,
            kg_state: None,
            kg_sha256: None,
            bot_skill_v2_enabled: None,
            bot_skill_v2_sha256: None,
            plugin_v2_state: None,
            plugin_v2_sha256: None,
            contract_id: None,
            contract_scope: None,
            contract_state: None,
            contract_sha256: None,
            sha_consistent: true,
            drift_notes: Vec::new(),
        })
}

pub fn project_unified_skill_registry(
    db: &StateDb,
    bot_slug: Option<&str>,
    kg_skills: &[KgSkillSnapshot],
) -> Result<UnifiedRegistryProjection, PluginError> {
    let mut map: BTreeMap<String, UnifiedSkillEntry> = BTreeMap::new();

    for k in kg_skills {
        if let Some(filter) = bot_slug {
            if k.bot_slug != filter {
                continue;
            }
        }
        let key = format!("bot:{}:{}", k.bot_slug, k.name);
        let entry = ensure_entry(&mut map, key, &k.name, Some(k.bot_slug.clone()));
        entry.kg_state = Some(k.state.clone());
        entry.kg_sha256 = Some(k.content_sha256.clone());
    }

    let bot_skills = db.list_bot_skills_v2(bot_slug)?;
    for bs in bot_skills {
        let key = format!("bot:{}:{}", bs.bot_slug, bs.slug);
        let entry = ensure_entry(&mut map, key, &bs.slug, Some(bs.bot_slug.clone()));
        entry.bot_skill_v2_enabled = Some(bs.enabled);
        entry.bot_skill_v2_sha256 = Some(bs.content_sha256);
    }

    let plugins = db.list_plugins_v2()?;
    for plg in plugins {
        let key = format!("plugin:{}", plg.slug);
        let entry = ensure_entry(&mut map, key, &plg.slug, None);
        entry.plugin_v2_state = Some(plg.state.as_str().to_string());
        entry.plugin_v2_sha256 = Some(plg.content_sha256);
    }

    let contracts = db.list_verified_skill_contracts(None, None, None)?;
    for c in contracts {
        if let Some(filter) = bot_slug {
            if c.scope == "bot_local" && c.owner_bot_slug.as_deref() != Some(filter) {
                continue;
            }
        }
        let key = match c.scope.as_str() {
            "central" => format!("central:{}", c.skill_slug),
            _ => format!(
                "bot:{}:{}",
                c.owner_bot_slug.as_deref().unwrap_or(""),
                c.skill_slug
            ),
        };
        let entry = ensure_entry(&mut map, key, &c.skill_slug, c.owner_bot_slug.clone());
        entry.contract_id = Some(c.contract_id);
        entry.contract_scope = Some(c.scope);
        entry.contract_state = Some(c.state);
        entry.contract_sha256 = Some(c.content_sha256);
    }

    let mut consistent_entries = 0usize;
    let mut drift_count = 0usize;
    for entry in map.values_mut() {
        let mut shas = Vec::new();
        if let Some(ref s) = entry.kg_sha256 {
            if !s.is_empty() {
                shas.push(("kg.skill_registry", s.as_str()));
            }
        }
        if let Some(ref s) = entry.bot_skill_v2_sha256 {
            if !s.is_empty() {
                shas.push(("state.bot_skills_v2", s.as_str()));
            }
        }
        if let Some(ref s) = entry.plugin_v2_sha256 {
            if !s.is_empty() {
                shas.push(("state.plugins_v2", s.as_str()));
            }
        }
        if let Some(ref s) = entry.contract_sha256 {
            if !s.is_empty() {
                shas.push(("state.verified_skill_contracts", s.as_str()));
            }
        }
        if let Some((first_src, first_sha)) = shas.first().copied() {
            for (src, sha) in &shas[1..] {
                if *sha != first_sha {
                    entry.sha_consistent = false;
                    entry
                        .drift_notes
                        .push(format!("sha256 mismatch: {first_src} != {src}"));
                }
            }
        }
        if entry.contract_state.as_deref() == Some("quarantined")
            && entry.bot_skill_v2_enabled == Some(true)
        {
            entry.sha_consistent = false;
            entry
                .drift_notes
                .push("quarantined contract still enabled in bot_skills_v2".to_string());
        }
        if entry.sha_consistent {
            consistent_entries += 1;
        } else {
            drift_count += 1;
        }
    }

    let entries: Vec<UnifiedSkillEntry> = map.into_values().collect();
    Ok(UnifiedRegistryProjection {
        total_entries: entries.len(),
        consistent_entries,
        drift_count,
        entries,
    })
}

/// Synchronize a `verified_skill_contracts` record into `state.db` v13 `bot_skills_v2`
/// non-destructively (enabled only when `active` or `central_verified`).
pub fn sync_verified_contract_projection(
    db: &StateDb,
    contract: &VerifiedSkillContractRecord,
) -> Result<(), PluginError> {
    let Some(ref bot_slug) = contract.owner_bot_slug else {
        return Ok(());
    };
    let enabled = matches!(contract.state.as_str(), "active" | "central_verified");
    db.upsert_bot_skill_v2(
        bot_slug,
        &contract.skill_slug,
        &contract.skill_slug,
        "verified_contract",
        &contract.contract_id,
        &contract.content_sha256,
        &contract.skill_md,
        if enabled { "ok" } else { "pending" },
        "[]",
        enabled,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::{VerifiedSkillScope, VerifiedSkillState};
    use jeo_bot_store::NewVerifiedSkillContract;

    #[test]
    fn bridges_kg_bot_skills_plugins_and_verified_contracts_and_detects_drift() {
        let db = StateDb::open_in_memory().unwrap();
        let sha = "a".repeat(64);
        let c = db
            .insert_verified_skill_contract(&NewVerifiedSkillContract {
                scope: VerifiedSkillScope::BotLocal,
                owner_bot_slug: Some("alpha".into()),
                skill_slug: "pr-check".into(),
                content_sha256: sha.clone(),
                previous_valid_sha256: None,
                contract_json: "{}".into(),
                skill_md: "# PR Check".into(),
                skill_toon: "N:pr-check".into(),
                source_run_ids_json: "[]".into(),
                sandbox_backend: "seatbelt".into(),
                state: VerifiedSkillState::Active,
            })
            .unwrap();
        sync_verified_contract_projection(&db, &c).unwrap();

        let proj_ok = project_unified_skill_registry(
            &db,
            Some("alpha"),
            &[KgSkillSnapshot {
                bot_slug: "alpha".into(),
                name: "pr-check".into(),
                state: "active".into(),
                content_sha256: sha.clone(),
            }],
        )
        .unwrap();
        assert_eq!(proj_ok.total_entries, 1);
        assert_eq!(proj_ok.drift_count, 0);
        assert!(proj_ok.entries[0].sha_consistent);

        let proj_drift = project_unified_skill_registry(
            &db,
            Some("alpha"),
            &[KgSkillSnapshot {
                bot_slug: "alpha".into(),
                name: "pr-check".into(),
                state: "active".into(),
                content_sha256: "b".repeat(64),
            }],
        )
        .unwrap();
        assert_eq!(proj_drift.drift_count, 1);
        assert!(!proj_drift.entries[0].sha_consistent);
    }
}
