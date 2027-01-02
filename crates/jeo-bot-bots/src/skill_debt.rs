//! Phase S4-B Skill Debt Pruner:
//! Tracks HSEG overlap, 14-day fixed-point half-life decay, 30-day stale idle, and
//! `Quality` failure rate `>= 60%` (sample `>= 5`). Strictly ignores `Infra` failures
//! (e.g., HTTP `503` / timeout / `SQLITE_BUSY` leave active skills `active`).
//! On breach, atomically moves payload to `.quarantine/`, marks contract `quarantined`,
//! disables `bot_skills_v2`, and rolls back `content_sha256` to `previous_valid_sha256`.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_agent::classify_skill_failure_kind;
use jeo_bot_policy::{
    decay_score_14d_milli, extract_skill_semantic_terms, should_quarantine_for_skill_debt,
    VerifiedSkillState, CONTRACT_OVERLAP_WARN_BPS,
};
use jeo_bot_store::{
    random_hex, write_private_file, VerifiedSkillContractRecord, VerifiedSkillTransitionPatch,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDebtReport {
    pub action: String,
    pub reason: String,
    pub overlap_bps: u32,
    pub overlap_warning: bool,
    pub idle_days: u32,
    pub decayed_score_milli: u32,
    pub quality_sample_count: u32,
    pub quality_failure_rate_bps: u32,
    pub infra_failures: u32,
    pub quarantine_batch_id: Option<String>,
    pub rolled_back_to_sha256: Option<String>,
    pub contract: VerifiedSkillContractRecord,
}

pub struct SkillDebtPruner;

impl SkillDebtPruner {
    /// Record an active turn outcome on a verified skill contract using
    /// `classify_skill_failure_kind` so `Infra` errors never pollute `Quality` failure rate.
    pub fn record_execution(
        orch: &BotOrchestrator,
        contract_id: &str,
        succeeded: bool,
        error_text: Option<&str>,
    ) -> Result<VerifiedSkillContractRecord, BotsError> {
        let db = orch.home.open_db()?;
        let kind = if succeeded {
            None
        } else {
            Some(classify_skill_failure_kind(
                error_text.unwrap_or("quality rubric failure"),
            ))
        };
        Ok(db.record_verified_skill_turn_outcome(contract_id, succeeded, kind)?)
    }

    pub fn evaluate_and_prune(
        orch: &BotOrchestrator,
        contract_id: &str,
        idle_days_override: Option<u32>,
    ) -> Result<SkillDebtReport, BotsError> {
        let db = orch.home.open_db()?;
        let current = db
            .get_verified_skill_contract(contract_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("contract '{contract_id}' not found")))?;
        let bot_slug = current
            .owner_bot_slug
            .as_deref()
            .unwrap_or(jeo_bot_policy::RESERVED_CENTRAL_BOT_SLUG);

        let tokens = extract_skill_semantic_terms(
            &current.skill_slug,
            &current.contract_json,
            &current.skill_md,
        );
        let overlaps = db.find_hseg_overlap_candidates(bot_slug, Some(contract_id), &tokens)?;
        let overlap_bps = overlaps.first().map(|x| x.2).unwrap_or(0);
        let overlap_warning = overlap_bps >= CONTRACT_OVERLAP_WARN_BPS;

        let idle_days = idle_days_override.unwrap_or(0);
        let decayed_score_milli = decay_score_14d_milli(1000, idle_days);
        let q_samples = current.quality_sample_count();
        let q_rate_bps = current.quality_failure_rate_bps();

        let breach = should_quarantine_for_skill_debt(
            overlap_bps,
            idle_days,
            decayed_score_milli,
            q_samples,
            q_rate_bps,
        );
        if !breach {
            return Ok(SkillDebtReport {
                action: "kept_active".to_string(),
                reason: "within healthy debt thresholds (infra failures excluded)".to_string(),
                overlap_bps,
                overlap_warning,
                idle_days,
                decayed_score_milli,
                quality_sample_count: q_samples,
                quality_failure_rate_bps: q_rate_bps,
                infra_failures: current.infra_failures,
                quarantine_batch_id: None,
                rolled_back_to_sha256: None,
                contract: current,
            });
        }

        let reason = if overlap_bps >= jeo_bot_policy::CONTRACT_OVERLAP_HARD_REJECT_BPS {
            format!("hseg_overlap_{overlap_bps}_bps")
        } else if q_samples >= jeo_bot_policy::MIN_DEBT_FAILURE_SAMPLE
            && q_rate_bps >= jeo_bot_policy::CONTRACT_HIGH_FAILURE_RATE_BPS
        {
            format!("quality_failure_rate_{q_rate_bps}_bps")
        } else {
            format!("stale_idle_{idle_days}_days_decay_{decayed_score_milli}")
        };

        let mut batch_id_opt = None;
        if let Some(ref owner) = current.owner_bot_slug {
            let skills_root = orch.home.bot_dir(owner).join("skills");
            let skill_dir = skills_root.join(&current.skill_slug);
            if skill_dir.is_dir() {
                let batch_id = format!("q-debt-{}", random_hex(5)?);
                let q_root = skills_root.join(".quarantine").join(&batch_id);
                fs::create_dir_all(&q_root)?;
                let manifest = json!({
                    "batch_id": batch_id,
                    "bot_slug": owner,
                    "skill_name": current.skill_slug,
                    "content_sha256": current.content_sha256,
                    "previous_valid_sha256": current.previous_valid_sha256,
                    "pre_quarantine_state": current.state,
                    "reason": reason,
                    "created_at": jeo_bot_store::now_iso(),
                });
                write_private_file(
                    &q_root.join("manifest.json"),
                    &serde_json::to_vec_pretty(&manifest)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
                )?;
                fs::rename(&skill_dir, q_root.join(&current.skill_slug))?;
                batch_id_opt = Some(batch_id);
            }
            let _ = db.set_bot_skill_v2_enabled(owner, &current.skill_slug, false);
        }

        let cur_state =
            VerifiedSkillState::from_str(&current.state).map_err(BotsError::InvalidArg)?;
        let mut updated = if cur_state != VerifiedSkillState::Quarantined
            && cur_state != VerifiedSkillState::Retired
        {
            db.transition_verified_skill_state_cas(
                contract_id,
                cur_state,
                VerifiedSkillState::Quarantined,
                &VerifiedSkillTransitionPatch::default(),
            )?
        } else {
            current.clone()
        };

        let rolled_back_to_sha256 = db.rollback_verified_skill_to_previous_sha(contract_id)?;
        if let Some(ref rb) = rolled_back_to_sha256 {
            updated.content_sha256 = rb.clone();
        }

        Ok(SkillDebtReport {
            action: "quarantined".to_string(),
            reason,
            overlap_bps,
            overlap_warning,
            idle_days,
            decayed_score_milli,
            quality_sample_count: q_samples,
            quality_failure_rate_bps: q_rate_bps,
            infra_failures: updated.infra_failures,
            quarantine_batch_id: batch_id_opt,
            rolled_back_to_sha256,
            contract: updated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::VerifiedSkillScope;
    use jeo_bot_store::{BotHome, NewVerifiedSkillContract};

    #[test]
    fn infra_failures_keep_active_and_quality_failures_quarantine_with_rollback() {
        let rand = random_hex(6).unwrap();
        let base = std::env::temp_dir().join(format!("jeobts-s4b-debt-unit-{rand}"));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.join("home")));
        orch.init().unwrap();

        let skill_slug = "debt-check";
        let skill_dir = orch.home.bot_dir("alpha").join("skills").join(skill_slug);
        fs::create_dir_all(&skill_dir).unwrap();
        write_private_file(&skill_dir.join("SKILL.md"), b"# Debt Check\n").unwrap();

        let prev_sha = "1".repeat(64);
        let cur_sha = "2".repeat(64);
        let db = orch.home.open_db().unwrap();
        let c = db
            .insert_verified_skill_contract(&NewVerifiedSkillContract {
                scope: VerifiedSkillScope::BotLocal,
                owner_bot_slug: Some("alpha".into()),
                skill_slug: skill_slug.into(),
                content_sha256: cur_sha.clone(),
                previous_valid_sha256: Some(prev_sha.clone()),
                contract_json: "{}".into(),
                skill_md: "# Debt Check\n".into(),
                skill_toon: "N:debt-check\nD:Debt check.\n".into(),
                source_run_ids_json: "[]".into(),
                sandbox_backend: "seatbelt".into(),
                state: VerifiedSkillState::Active,
            })
            .unwrap();
        db.upsert_bot_skill_v2(
            "alpha",
            skill_slug,
            skill_slug,
            "verified_contract",
            &c.contract_id,
            &cur_sha,
            "# Debt Check\n",
            "ok",
            "[]",
            true,
        )
        .unwrap();
        drop(db);

        // (a) 10 consecutive HTTP 503 Infra failures leave active skill active.
        for _ in 0..10 {
            SkillDebtPruner::record_execution(
                &orch,
                &c.contract_id,
                false,
                Some("HTTP 503 Service Unavailable"),
            )
            .unwrap();
        }
        let infra_rep = SkillDebtPruner::evaluate_and_prune(&orch, &c.contract_id, None).unwrap();
        assert_eq!(infra_rep.action, "kept_active");
        assert_eq!(infra_rep.infra_failures, 10);
        assert_eq!(infra_rep.quality_sample_count, 0);
        assert_eq!(infra_rep.contract.state, "active");
        assert!(skill_dir.is_dir());

        // (b) 5 Quality failures atomically quarantine payload, disable bot_skills_v2, and roll back SHA.
        for _ in 0..5 {
            SkillDebtPruner::record_execution(
                &orch,
                &c.contract_id,
                false,
                Some("output violated rubric constraint"),
            )
            .unwrap();
        }
        let q_rep = SkillDebtPruner::evaluate_and_prune(&orch, &c.contract_id, None).unwrap();
        assert_eq!(q_rep.action, "quarantined");
        assert_eq!(q_rep.contract.state, "quarantined");
        assert_eq!(q_rep.quality_sample_count, 5);
        assert_eq!(q_rep.infra_failures, 10);
        assert_eq!(
            q_rep.rolled_back_to_sha256.as_deref(),
            Some(prev_sha.as_str())
        );
        assert_eq!(q_rep.contract.content_sha256, prev_sha);
        assert!(!skill_dir.exists());

        let batch_id = q_rep.quarantine_batch_id.expect("quarantine batch id");
        let manifest_path = orch
            .home
            .bot_dir("alpha")
            .join("skills")
            .join(".quarantine")
            .join(&batch_id)
            .join("manifest.json");
        assert!(manifest_path.is_file());

        let db2 = orch.home.open_db().unwrap();
        let bs = db2
            .list_bot_skills_v2(Some("alpha"))
            .unwrap()
            .into_iter()
            .find(|s| s.slug == skill_slug)
            .expect("bot_skills_v2 row");
        assert!(!bs.enabled);

        let _ = fs::remove_dir_all(&base);
    }
}
